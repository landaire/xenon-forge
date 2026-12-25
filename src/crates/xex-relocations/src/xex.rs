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
use xex2::imports::ImportLibrary;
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
/// The size of an image info whose last field is the header hash, with the
/// signature.
const IMAGE_INFO_MIN_LEN: u32 = (HEADER_HASH + HASH_LEN - SIGNATURE) as u32;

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

/// `xex` with its import libraries where the hypervisor accepts them, signed
/// again with the development key. Without a change to make, `None`.
pub fn align_imports(xex: &[u8]) -> Result<Option<Vec<u8>>> {
    let parsed = parse(xex)?;
    if directory_shift(&parsed, xex, 0)? == 0 {
        return Ok(None);
    }

    lay_out_headers(xex, &parsed, None).map(Some)
}

/// The modules that `xex` imports from.
pub fn import_libraries(xex: &Xex2) -> Result<Vec<ImportLibrary>> {
    let present = xex.header.optional_headers.contains_key(&(OptionalHeaderKey::ImportLibraries as u32));

    match xex.header.import_table() {
        Some(table) => Ok(table.libraries),
        None if present => Err(RelocationError::MalformedImports),
        None => Ok(Vec::new()),
    }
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
    if let Some(last) = relocations.last()
        && last.offset as usize + 2 > image.len()
    {
        return Err(RelocationError::OutsideImage { offset: last.offset });
    }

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
    lay_out_headers(xex, parsed, Some(data))
}

/// Move the headers of `xex` to make room for the relocations `added` and to
/// align the import libraries, and sign it again.
fn lay_out_headers(xex: &[u8], parsed: &Xex2, added: Option<&[u8]>) -> Result<Vec<u8>> {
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
    let shift = directory_shift(parsed, xex, if added.is_some() { DIRECTORY_ENTRY_LEN } else { 0 })?;
    let data = added.unwrap_or_default();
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
    entries.extend(added.map(|_| (HEADER_KEY, data_offset as u32)));
    // The kernel finds a key with a binary search.
    entries.sort_unstable();

    let mut out = Vec::with_capacity(len + xex.len() - headers.len());
    out.extend_from_slice(&headers[..DIRECTORY]);
    for (key, value) in &entries {
        out.extend_from_slice(&key.to_be_bytes());
        out.extend_from_slice(&value.to_be_bytes());
    }
    out.resize(directory_end + shift, 0);
    out.extend_from_slice(&headers[directory_end..used]);
    out.extend_from_slice(data);
    out.resize(len, 0);
    write_word(&mut out[DATA_OFFSET..], len as u32);
    write_word(&mut out[SECURITY_OFFSET..], (security_offset + shift) as u32);
    write_word(&mut out[DIRECTORY_COUNT..], entries.len() as u32);
    out.extend_from_slice(&xex[headers.len()..]);

    sign_headers(&mut out)?;

    Ok(out)
}

/// How far the header data of `xex` moves, at least by `minimum`. The
/// hypervisor hashes each import library from one 4 KB page of the headers and
/// refuses the module when an entry crosses into the next, so the data moves
/// on until every entry lies in one page.
fn directory_shift(parsed: &Xex2, xex: &[u8], minimum: usize) -> Result<usize> {
    const PAGE_SIZE: usize = 0x1000;

    let Some(span) = parsed.header.optional_header_source_range(xex, OptionalHeaderKey::ImportLibraries) else {
        return Ok(minimum);
    };
    let imports = span.as_range();
    let libraries = library_entry_ranges(&xex[imports.clone()]).ok_or(RelocationError::MalformedImports)?;

    (minimum..minimum + PAGE_SIZE)
        .step_by(4)
        .find(|shift| {
            libraries.iter().all(|library| {
                let first = imports.start + shift + library.start + IMPORT_HASHED;
                let last = imports.start + shift + library.end - 1;
                first / PAGE_SIZE == last / PAGE_SIZE
            })
        })
        .ok_or(RelocationError::ImportsTooLarge)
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
        let entries = xex[resources].get_mut(FIRST_RESOURCE..).ok_or(RelocationError::MalformedResources)?;
        let (entries, []) = entries.as_chunks_mut::<RESOURCE_LEN>() else {
            return Err(RelocationError::MalformedResources);
        };
        for resource in entries {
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
        let records = entry.get_mut(RECORDS..).ok_or(RelocationError::MalformedImports)?;
        for record in records.as_chunks_mut::<4>().0 {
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

/// `xex`, with headers of which every part lies where the functions here
/// expect it: the directory, then the data of the optional headers and the
/// security info, all before the image.
fn parse(xex: &[u8]) -> Result<Xex2> {
    let parsed = Xex2::parse(xex).map_err(unreadable)?;
    let header = &parsed.header;
    let headers = &xex[..header.data_offset as usize];
    let malformed = |what| RelocationError::MalformedXex { what };

    let directory_end = DIRECTORY as u64 + u64::from(header.optional_header_count) * DIRECTORY_ENTRY_LEN as u64;
    let directory = usize::try_from(directory_end).ok().and_then(|end| headers.get(DIRECTORY..end));
    let directory = directory.ok_or(malformed("the directory ends behind the headers"))?;
    let is_data = |start: u32, len: u32| {
        let end = u64::from(start) + u64::from(len);
        u64::from(start) >= directory_end && end <= headers.len() as u64
    };

    for entry in directory.as_chunks::<DIRECTORY_ENTRY_LEN>().0 {
        let key = read_word(&entry[..4]);
        let start = read_word(&entry[4..]);
        let len = match key & 0xFF {
            // The entry holds the value itself.
            0 | 1 => continue,
            // The data starts with its size, which the parser found.
            0xFF => read_word(&xex[start as usize..]),
            words => words * 4,
        };
        if !is_data(start, len) {
            return Err(malformed("the data of an optional header is outside them"));
        }
    }

    let security_len = parsed.security_info.header_size;
    // The image info with the signature that its size counts.
    let info_len = parsed.security_info.image_info.info_size;
    let info_fits = (IMAGE_INFO_MIN_LEN..=security_len.saturating_sub(SIGNATURE as u32)).contains(&info_len);
    if !is_data(header.security_offset, security_len) || !info_fits {
        return Err(malformed("the security info does not fit"));
    }

    Ok(parsed)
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

#[cfg(test)]
mod tests {
    use xex2::builder::Xex2Builder;
    use xex2::opt::ModuleFlags;
    use xex2::opt::ResourceEntry;
    use xex2::opt::ResourceName;

    use super::*;

    const BASE: u32 = 0x8800_0000;
    const TO: u32 = 0x8900_0000;
    const IMAGE_LEN: usize = 0x2_0000;

    /// A PE image with one section of code, which starts with its own address.
    fn image() -> Vec<u8> {
        const HEADER: usize = 0x80;
        const OPTIONAL_HEADER_LEN: u16 = 0xE0;
        const SECTION: usize = HEADER + 24 + OPTIONAL_HEADER_LEN as usize;
        const CODE: u32 = 0x6000_0020;

        let mut image = vec![0; IMAGE_LEN];
        let mut write = |at: usize, bytes: &[u8]| image[at..][..bytes.len()].copy_from_slice(bytes);
        write(0, b"MZ");
        write(0x3C, &(HEADER as u32).to_le_bytes());
        write(HEADER, b"PE\0\0");
        write(HEADER + 6, &1u16.to_le_bytes());
        write(HEADER + 20, &OPTIONAL_HEADER_LEN.to_le_bytes());
        write(HEADER + 24, &0x010Bu16.to_le_bytes());
        write(HEADER + 52, &BASE.to_le_bytes());
        write(0x1_0000, &(BASE + 0x1_0000).to_be_bytes());
        for (field, value) in [(8, 0x1_0000), (12, 0x1_0000), (16, 0x1_0000), (20, 0x1_0000), (36, CODE)] {
            write(SECTION + field, &u32::to_le_bytes(value));
        }

        image
    }

    fn builder() -> Xex2Builder {
        // Addresses by copies of a parsed one: xex2 does not export the type.
        let xex = Xex2Builder::new(image()).build().unwrap();
        let mut base = parse(&xex).unwrap().security_info.image_info.load_address;
        base.0 = BASE;
        let mut code = base;
        code.0 += 0x1_0000;

        Xex2Builder::new(image())
            .load_address(base)
            .entry_point(code)
            .module_flags(ModuleFlags::TITLE | ModuleFlags::DLL)
            .resources(vec![ResourceEntry { name: ResourceName::new("data").unwrap(), address: code, size: 0x10 }])
    }

    fn relocatable() -> Vec<u8> {
        attach(&builder().build().unwrap(), vec![Relocation::big(0x1_0000)]).unwrap()
    }

    /// The position in `xex` of the data of the optional header `key`.
    fn data(xex: &[u8], key: OptionalHeaderKey) -> usize {
        let entry = (DIRECTORY..).step_by(DIRECTORY_ENTRY_LEN).find(|at| read_word(&xex[*at..]) == key as u32);
        read_word(&xex[entry.unwrap() + 4..]) as usize
    }

    #[test]
    fn a_move_and_the_move_back_leave_the_module() {
        let xex = relocatable();

        let moved = rebase(&xex, TO).unwrap();

        let resources = data(&moved, OptionalHeaderKey::ResourceInfo);
        assert_eq!(read_word(&moved[resources + 4 + 8..]), TO + 0x1_0000);
        let moved_image = parse(&moved).unwrap().extract_basefile(&moved).unwrap();
        assert_eq!(read_word(&moved_image[0x1_0000..]), TO + 0x1_0000);
        assert_eq!(image_base_offset(&moved_image).map(|at| moved_image[at as usize + 3]), Some(0x89));
        assert_eq!(rebase(&moved, BASE).unwrap(), xex);
    }

    #[test]
    fn a_malformed_resource_table_is_refused() {
        let xex = relocatable();
        let resources = data(&xex, OptionalHeaderKey::ResourceInfo);

        for len in [0, 1, 3, 4 + 15, 4 + 17] {
            let mut xex = xex.clone();
            write_word(&mut xex[resources..], len);
            sign_headers(&mut xex).unwrap();
            assert!(matches!(rebase(&xex, TO), Err(RelocationError::MalformedResources)), "{len}");
        }
    }

    #[test]
    fn headers_outside_their_place_are_refused() {
        let xex = relocatable();
        let security = read_word(&xex[SECURITY_OFFSET..]);
        let resources = DIRECTORY + 4;

        for (at, value) in [
            // The headers end inside the directory.
            (DATA_OFFSET, 0x20),
            (DIRECTORY_COUNT, 0x100),
            // The first optional header overlaps the directory or ends behind the headers.
            (resources, 0x18),
            (resources, xex.len() as u32 - 4),
            (SECURITY_OFFSET, 0x18),
            (security as usize, 0xFFFF_FFFF),
            (security as usize + IMAGE_INFO, 0x80),
            (security as usize + IMAGE_INFO, 0xFFFF_FFFF),
        ] {
            let mut xex = xex.clone();
            write_word(&mut xex[at..], value);
            assert!(rebase(&xex, TO).is_err(), "{value:#x} at {at:#x}");
            assert!(align_imports(&xex).is_err(), "{value:#x} at {at:#x}");
        }
    }

    #[test]
    fn a_relocation_outside_the_image_is_refused() {
        let xex = builder().build().unwrap();

        for offset in [IMAGE_LEN as u32 - 1, 0xFFFF_FFFF] {
            let result = attach(&xex, vec![Relocation::big(offset)]);
            assert!(matches!(result, Err(RelocationError::OutsideImage { .. })), "{offset:#x}");
        }
    }
}
