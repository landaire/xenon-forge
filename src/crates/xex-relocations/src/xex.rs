//! Changes to a finished XEX: the relocation header, and another load address.

use xecrypt::ConsoleKind;
use xecrypt::RsaKeyKind;
use xecrypt::symmetric::xe_crypt_rot_sum_sha;
use xecrypt::symmetric::xe_crypt_sha;
use xecrypt::xex_sig;
use xex2::Xex2;
use xex2::hashes::compute_header_hash;
use xex2::header::OptionalHeaderKey;
use xex2::header::OptionalHeaderValue;
use xex2::imports::library_entry_ranges;
use xex2::opt::ImageFlags;

use crate::error::RelocationError;
use crate::pe::image_base_offset;
use crate::pe::pe_relocations;
use crate::relocation::HEADER_KEY;
use crate::relocation::Relocation;
use crate::relocation::apply;
use crate::relocation::decode;
use crate::relocation::encode;
use crate::relocation::sort;

// Offsets in the file.
const DATA_OFFSET: usize = 0x08;
const SECURITY_OFFSET: usize = 0x10;
const DIRECTORY_COUNT: usize = 0x14;
const DIRECTORY: usize = 0x18;
const DIRECTORY_ENTRY_LEN: usize = 8;

// Offsets in the security info.
const SIGNATURE: usize = 0x008;
const SIGNATURE_LEN: usize = 0x100;
const IMAGE_INFO: usize = 0x108;
const LOAD_ADDRESS: usize = 0x110;
const IMPORT_TABLE_HASH: usize = 0x12C;
const EXPORT_TABLE_ADDRESS: usize = 0x160;
const HEADER_HASH: usize = 0x164;
const HASH_LEN: usize = 20;

/// Offset in the entry of an import library of what its hash covers: all but
/// the size of the entry.
const IMPORT_HASHED: usize = 4;

type Result<T, E = RelocationError> = std::result::Result<T, E>;

/// Make `xex` relocatable and sign it again with the development key.
/// `linked` are the fields of the linker's relocations, without those in the
/// slots and thunks of imports, which the loader writes.
pub fn attach(xex: &[u8], linked: Vec<Relocation>) -> Result<Vec<u8>> {
    let parsed = parse(xex)?;
    let image = parsed.extract_basefile(xex).map_err(unreadable)?;
    let relocations = image_relocations(&parsed, &image, linked)?;

    attach_header(xex, &parsed, &encode(&relocations))
}

/// [`attach`] with the base relocations of `pe`, the PE file that the linker
/// of the Xbox 360 SDK wrote and that ImageXex made `xex` from.
pub fn attach_pe(xex: &[u8], pe: &[u8]) -> Result<Vec<u8>> {
    let parsed = parse(xex)?;
    let image = parsed.extract_basefile(xex).map_err(unreadable)?;
    let linked = pe_relocations(&parsed, &image, pe)?;
    let relocations = image_relocations(&parsed, &image, linked)?;

    attach_header(xex, &parsed, &encode(&relocations))
}

/// `linked`, the linker's relocations of `image`, the image of `xex`, with the
/// address fields that no linker knows: `ImageBase` in the PE header and the
/// image base in the export table.
pub fn image_relocations(xex: &Xex2, image: &[u8], linked: Vec<Relocation>) -> Result<Vec<Relocation>> {
    // The upper half of the image base is the low half of word 8.
    const EXPORT_TABLE_IMAGE_BASE: u32 = 8 * 4 + 2;

    let image_info = &xex.security_info.image_info;
    let mut relocations = linked;
    let image_base = image_base_offset(image).ok_or(RelocationError::NoPeHeader)?;
    relocations.push(Relocation::little(image_base + 2));
    if image_info.export_table_address != 0 {
        let table = image_info.export_table_address.wrapping_sub(image_info.load_address.0);
        relocations.push(Relocation::big(table.wrapping_add(EXPORT_TABLE_IMAGE_BASE)));
    }
    sort(&mut relocations)?;

    Ok(relocations)
}

/// `xex`, a relocatable module, moved to `load_address` and signed again with
/// the development key: the module that a link at that address gives.
pub fn rebase(xex: &[u8], load_address: u32) -> Result<Vec<u8>> {
    let parsed = parse(xex)?;
    let from = parsed.security_info.image_info.load_address.0;
    let delta = load_address.wrapping_sub(from);
    if (from | load_address) & 0xFFFF != 0 {
        return Err(RelocationError::UnalignedMove { from, to: load_address });
    }

    let Some(OptionalHeaderValue::Data(relocations)) = parsed.header.optional_headers.get(&HEADER_KEY) else {
        return Err(RelocationError::NotRelocatable);
    };
    let mut image = parsed.extract_basefile(xex).map_err(unreadable)?;
    apply(&mut image, &decode(relocations)?, (delta >> 16) as u16)?;

    let mut moved = xex.to_vec();
    move_headers(&mut moved, &parsed, delta)?;
    sign_headers(&mut moved)?;

    // Stores the image in the format of the file and hashes its pages.
    let mut out = Vec::with_capacity(moved.len());
    parse(&moved)?.rebuild(&moved).replace_pe(image).write_to(&mut out).map_err(unreadable)?;

    Ok(out)
}

/// Add the optional header `data` to `xex` and sign it again.
fn attach_header(xex: &[u8], parsed: &Xex2, data: &[u8]) -> Result<Vec<u8>> {
    // The loader reads the headers in units of 0x800 bytes, up to 64 KB.
    const HEADER_ALIGNMENT: usize = 0x800;
    const MAX_HEADER_LEN: usize = 0x1_0000;

    let header = &parsed.header;
    let security_offset = header.security_offset as usize;
    let security_len = parsed.security_info.header_size as usize;
    let count = header.optional_header_count as usize;
    let directory_end = DIRECTORY + count * DIRECTORY_ENTRY_LEN;

    // Everything after the directory moves to make room for the new entry,
    // whose data follows the old headers.
    let shift = directory_shift(parsed, xex)?;
    let headers = &xex[..header.data_offset as usize];
    let used = headers.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1);
    let used = used.max(security_offset + security_len).next_multiple_of(4);
    let data_offset = used + shift;
    let len = (data_offset + data.len()).next_multiple_of(HEADER_ALIGNMENT).max(headers.len());
    if len > MAX_HEADER_LEN {
        return Err(RelocationError::HeadersTooLarge { len });
    }

    let mut entries = headers[DIRECTORY..directory_end]
        .as_chunks::<DIRECTORY_ENTRY_LEN>()
        .0
        .iter()
        .map(|entry| {
            let key = read_word(&entry[..4]);
            let value = read_word(&entry[4..]);
            // Keys of size class 0 and 1 hold their value; others an offset.
            let moves = key & 0xFF > 1;
            (key, if moves { value + shift as u32 } else { value })
        })
        .collect::<Vec<_>>();
    entries.push((HEADER_KEY, data_offset as u32));
    // The kernel finds a key with a binary search.
    entries.sort_unstable();

    let mut out = Vec::with_capacity(len + xex.len() - headers.len());
    out.extend_from_slice(&headers[..DIRECTORY]);
    for (key, value) in entries {
        out.extend_from_slice(&key.to_be_bytes());
        out.extend_from_slice(&value.to_be_bytes());
    }
    out.resize(directory_end + shift, 0);
    out.extend_from_slice(&headers[directory_end..used]);
    out.extend_from_slice(data);
    out.resize(len, 0);
    write_word(&mut out[DATA_OFFSET..], len as u32);
    write_word(&mut out[SECURITY_OFFSET..], (security_offset + shift) as u32);
    write_word(&mut out[DIRECTORY_COUNT..], count as u32 + 1);
    out.extend_from_slice(&xex[headers.len()..]);

    sign_headers(&mut out)?;

    Ok(out)
}

/// How far the header data of `xex` moves for one more directory entry. The
/// hypervisor hashes each import library from one 4 KB page of the headers and
/// refuses the module when an entry crosses into the next, so the data moves
/// on until every entry lies in one page.
fn directory_shift(parsed: &Xex2, xex: &[u8]) -> Result<usize> {
    const PAGE_SIZE: usize = 0x1000;

    let Some(span) = parsed.header.optional_header_source_range(xex, OptionalHeaderKey::ImportLibraries) else {
        return Ok(DIRECTORY_ENTRY_LEN);
    };
    let imports = span.as_range();
    let libraries = library_entry_ranges(&xex[imports.clone()]).ok_or(RelocationError::MalformedImports)?;

    (DIRECTORY_ENTRY_LEN..DIRECTORY_ENTRY_LEN + PAGE_SIZE)
        .step_by(4)
        .find(|shift| {
            libraries.iter().all(|library| {
                let first = imports.start + shift + library.start + IMPORT_HASHED;
                let last = imports.start + shift + library.end - 1;
                first / PAGE_SIZE == last / PAGE_SIZE
            })
        })
        .ok_or(RelocationError::MalformedImports)
}

/// Add `delta` to every address in the headers of `xex`, which `parsed` was
/// read from.
fn move_headers(xex: &mut [u8], parsed: &Xex2, delta: u32) -> Result<()> {
    const TLS_RAW_DATA_ADDRESS: usize = 4;
    const FIRST_RESOURCE: usize = 4;
    const RESOURCE_LEN: usize = 16;
    const RESOURCE_ADDRESS: usize = 8;

    let header = &parsed.header;
    let security_offset = header.security_offset as usize;
    let range = |key| header.optional_header_source_range(xex, key).map(|span| span.as_range());
    let tls = range(OptionalHeaderKey::TlsInfo);
    let resources = range(OptionalHeaderKey::ResourceInfo);
    let imports = range(OptionalHeaderKey::ImportLibraries);

    move_address(&mut xex[security_offset + LOAD_ADDRESS..], delta);
    move_address(&mut xex[security_offset + EXPORT_TABLE_ADDRESS..], delta);

    let directory_end = DIRECTORY + header.optional_header_count as usize * DIRECTORY_ENTRY_LEN;
    for entry in xex[DIRECTORY..directory_end].as_chunks_mut::<DIRECTORY_ENTRY_LEN>().0 {
        let key = read_word(&entry[..4]);
        if key == OptionalHeaderKey::EntryPoint as u32 || key == OptionalHeaderKey::ImageBaseAddress as u32 {
            move_address(&mut entry[4..], delta);
        }
    }

    if let Some(tls) = tls {
        move_address(&mut xex[tls][TLS_RAW_DATA_ADDRESS..], delta);
    }
    if let Some(resources) = resources {
        for resource in xex[resources][FIRST_RESOURCE..].as_chunks_mut::<RESOURCE_LEN>().0 {
            move_address(&mut resource[RESOURCE_ADDRESS..], delta);
        }
    }
    if let Some(imports) = imports
        && let Some(hash) = move_imports(&mut xex[imports], delta)?
    {
        xex[security_offset + IMPORT_TABLE_HASH..][..HASH_LEN].copy_from_slice(&hash);
    }

    Ok(())
}

/// Move the record addresses of the import libraries `blob`. Returns the hash
/// of the first library, `None` without libraries. Each library holds the
/// hash of the next one, so they are hashed from the last to the first.
fn move_imports(blob: &mut [u8], delta: u32) -> Result<Option<[u8; HASH_LEN]>> {
    const NEXT_HASH: usize = 4;
    const RECORDS: usize = 40;

    let libraries = library_entry_ranges(blob).ok_or(RelocationError::MalformedImports)?;

    let mut next_hash: Option<[u8; HASH_LEN]> = None;
    for library in libraries.into_iter().rev() {
        let entry = &mut blob[library];
        for record in entry[RECORDS..].as_chunks_mut::<4>().0 {
            move_address(record, delta);
        }
        if let Some(hash) = next_hash {
            entry[NEXT_HASH..][..HASH_LEN].copy_from_slice(&hash);
        }
        next_hash = Some(xe_crypt_sha(&entry[IMPORT_HASHED..]));
    }

    Ok(next_hash)
}

/// Write the header hash and the development signature of `xex`.
fn sign_headers(xex: &mut [u8]) -> Result<()> {
    let parsed = parse(xex)?;
    let security_offset = parsed.header.security_offset as usize;
    let hash = compute_header_hash(xex, &parsed.header, &parsed.security_info).map_err(unreadable)?;
    xex[security_offset + HEADER_HASH..][..HASH_LEN].copy_from_slice(&*hash);

    let image_info = &parsed.security_info.image_info;
    let salt = if image_info.image_flags.contains(ImageFlags::REVOCATION_SALT) {
        xex_sig::SALT_XEX_REVOCATION
    } else {
        xex_sig::SALT_XEX
    };
    // The size counts the signature.
    let signed_len = image_info.info_size as usize - SIGNATURE_LEN;
    let digest = xe_crypt_rot_sum_sha(&xex[security_offset + IMAGE_INFO..][..signed_len], &[]);
    let key = RsaKeyKind::Executable.private_key(ConsoleKind::Devkit).map_err(RelocationError::SigningKey)?;
    xex[security_offset + SIGNATURE..][..SIGNATURE_LEN].copy_from_slice(&xex_sig::sign(&digest, salt, &key));

    Ok(())
}

fn parse(xex: &[u8]) -> Result<Xex2> {
    Xex2::parse(xex).map_err(unreadable)
}

fn unreadable(report: xex2::error::Report) -> RelocationError {
    RelocationError::Xex { report: report.to_string() }
}

/// Add `delta` to the address at the start of `field`. Zero is no address.
fn move_address(field: &mut [u8], delta: u32) {
    let address = read_word(field);
    if address != 0 {
        write_word(field, address.wrapping_add(delta));
    }
}

/// The big-endian word at the start of `bytes`, which hold one.
fn read_word(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn write_word(bytes: &mut [u8], value: u32) {
    bytes[..4].copy_from_slice(&value.to_be_bytes());
}
