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
use crate::relocation::Relocations;
use crate::relocation::decode;
use crate::relocation::encode;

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
    let headers = Headers::parse(xex)?;
    let image = headers.xex.extract_basefile(xex).map_err(unreadable)?;
    let relocations = image_relocations(&headers.xex, &image, linked)?;

    lay_out_headers(xex, &headers, Some(&encode(&relocations)))
}

/// [`attach`] with the base relocations of `pe`, the PE file that the linker
/// of the Xbox 360 SDK wrote and that ImageXex made `xex` from.
pub fn attach_pe(xex: &[u8], pe: &[u8]) -> Result<Vec<u8>> {
    let headers = Headers::parse(xex)?;
    let image = headers.xex.extract_basefile(xex).map_err(unreadable)?;
    let linked = pe_relocations(&headers.xex, &image, pe)?;
    let relocations = image_relocations(&headers.xex, &image, linked)?;

    lay_out_headers(xex, &headers, Some(&encode(&relocations)))
}

/// `xex` with its import libraries where the hypervisor accepts them, signed
/// again with the development key. Without a change to make, `None`.
pub fn align_imports(xex: &[u8]) -> Result<Option<Vec<u8>>> {
    let headers = Headers::parse(xex)?;
    if directory_shift(&headers.xex, xex, 0)? == 0 {
        return Ok(None);
    }

    lay_out_headers(xex, &headers, None).map(Some)
}

/// The headers of `xex`, checked as the other functions here expect them.
pub fn parse(xex: &[u8]) -> Result<Xex2> {
    Headers::parse(xex).map(|headers| headers.xex)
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
pub fn image_relocations(xex: &Xex2, image: &[u8], linked: Vec<Relocation>) -> Result<Relocations> {
    // The upper half of the image base is the low half of word 8.
    const EXPORT_TABLE_IMAGE_BASE: u32 = 8 * 4 + 2;

    let image_info = &xex.security_info.image_info;
    let mut relocations = linked;
    let image_base = image_base_offset(image).ok_or(RelocationError::NoPeHeader)?;
    relocations.push(Relocation::little(image_base + 2));
    if image_info.export_table_address != 0 {
        let offset = image_info
            .export_table_address
            .checked_sub(image_info.load_address.0)
            .and_then(|table| table.checked_add(EXPORT_TABLE_IMAGE_BASE))
            .ok_or(RelocationError::MalformedXex { what: "the export table is outside the image" })?;
        relocations.push(Relocation::big(offset));
    }

    Relocations::new(relocations, image.len())
}

/// `xex`, a relocatable module, moved to `load_address` and signed again with
/// the development key: the module that a link at that address gives.
pub fn rebase(xex: &[u8], load_address: u32) -> Result<Vec<u8>> {
    // Bits of an address that say how large the pages at it are.
    const REGION: u32 = 0xF000_0000;

    let parsed = parse(xex)?;
    let from = parsed.security_info.image_info.load_address.0;
    let delta = load_address.wrapping_sub(from);
    if (from | load_address) & 0xFFFF != 0 {
        return Err(RelocationError::UnalignedMove { from, to: load_address });
    }
    if (from ^ load_address) & REGION != 0 {
        return Err(RelocationError::DifferentPages { from, to: load_address });
    }

    let Some(OptionalHeaderValue::Data(relocations)) = parsed.header.optional_headers.get(&HEADER_KEY) else {
        return Err(RelocationError::NotRelocatable);
    };
    let mut image = parsed.extract_basefile(xex).map_err(unreadable)?;
    decode(relocations, image.len())?.apply(&mut image, (delta >> 16) as u16);

    let mut moved = xex.to_vec();
    move_headers(&mut moved, &parsed, delta)?;
    sign_headers(&mut moved)?;

    // Stores the image in the format of the file and hashes its pages.
    let mut out = Vec::with_capacity(moved.len());
    Xex2::parse(&moved)
        .map_err(unreadable)?
        .rebuild(&moved)
        .replace_pe(image)
        .write_to(&mut out)
        .map_err(unreadable)?;

    Ok(out)
}

/// Move the headers of `xex` to make room for the relocations `added` and to
/// align the import libraries, and sign it again.
fn lay_out_headers(xex: &[u8], Headers { xex: parsed, end }: &Headers, added: Option<&[u8]>) -> Result<Vec<u8>> {
    // The loader reads the headers in units of 0x800 bytes, up to 64 KB.
    const HEADER_ALIGNMENT: usize = 0x800;
    const MAX_HEADER_LEN: usize = 0x1_0000;

    let header = &parsed.header;
    let security_offset = header.security_offset as usize;
    let count = header.optional_header_count as usize;
    let directory_end = DIRECTORY + count * DIRECTORY_ENTRY_LEN;

    // Everything after the directory moves to make room for the new entry,
    // whose data follows the old headers.
    let shift = directory_shift(parsed, xex, if added.is_some() { DIRECTORY_ENTRY_LEN } else { 0 })?;
    let data = added.unwrap_or_default();
    let headers = &xex[..header.data_offset as usize];
    // Bytes that no part declares stay too.
    let end = headers.iter().rposition(|byte| *byte != 0).map_or(*end, |last| (last + 1).max(*end));
    let data_offset = end.next_multiple_of(4) + shift;
    let len = (data_offset + data.len()).next_multiple_of(HEADER_ALIGNMENT);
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
    out.extend_from_slice(&headers[directory_end..end]);
    out.resize(data_offset, 0);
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
        .ok_or(RelocationError::ImportsDoNotFit)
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

/// A XEX with headers of which every part lies where the functions here expect
/// it: the directory, then the data of the optional headers and the security
/// info, all apart from each other and before the image.
struct Headers {
    xex: Xex2,
    /// Where the last of these parts ends.
    end: usize,
}

impl Headers {
    fn parse(xex: &[u8]) -> Result<Self> {
        let parsed = Xex2::parse(xex).map_err(unreadable)?;
        let header = &parsed.header;
        let malformed = |what| RelocationError::MalformedXex { what };
        let headers = xex.get(..header.data_offset as usize).ok_or(malformed("they end behind the file"))?;

        let directory_end = (header.optional_header_count as usize)
            .checked_mul(DIRECTORY_ENTRY_LEN)
            .and_then(|len| len.checked_add(DIRECTORY))
            .ok_or(malformed("the directory ends behind them"))?;
        let directory = headers.get(DIRECTORY..directory_end).ok_or(malformed("the directory ends behind them"))?;

        let mut parts = Vec::with_capacity(directory.len() / DIRECTORY_ENTRY_LEN + 1);
        for entry in directory.as_chunks::<DIRECTORY_ENTRY_LEN>().0 {
            let key = read_word(&entry[..4]);
            let start = read_word(&entry[4..]) as usize;
            let len = match key & 0xFF {
                // The entry holds the value itself.
                0 | 1 => continue,
                // The data starts with its size.
                0xFF => match headers.get(start..).and_then(|data| data.first_chunk::<4>()) {
                    Some(size) => u32::from_be_bytes(*size),
                    None => return Err(malformed("the data of an optional header is outside")),
                },
                words => words * 4,
            };
            parts.push((start, len as usize));
        }

        let security_len = parsed.security_info.header_size;
        parts.push((header.security_offset as usize, security_len as usize));
        // The image info with the signature that its size counts.
        let info_len = parsed.security_info.image_info.info_size;
        if !(IMAGE_INFO_MIN_LEN..=security_len.saturating_sub(SIGNATURE as u32)).contains(&info_len) {
            return Err(malformed("the security info is too short"));
        }

        check_image_size(xex, &parsed)?;

        parts.sort_unstable();
        let mut end = directory_end;
        for (start, len) in parts {
            if start < end {
                return Err(malformed("two parts overlap"));
            }
            end = start.checked_add(len).filter(|end| *end <= headers.len()).ok_or(malformed("a part ends behind"))?;
        }

        Ok(Self { xex: parsed, end })
    }
}

/// Fail unless the pages in the security info of `parsed`, whose hashes the
/// console checks, are those of the image. Reading the image allocates both
/// sizes.
fn check_image_size(xex: &[u8], parsed: &Xex2) -> Result<()> {
    const PAGES: usize = 0x184;
    const PAGE_LEN: usize = 24;
    /// Images are in one region with pages of one size.
    const MAX_IMAGE_LEN: u64 = 0x1000_0000;

    let security_info = &parsed.security_info;
    let malformed = RelocationError::MalformedXex { what: "the pages are not those of the image" };
    let table = xex[parsed.header.security_offset as usize..]
        .get(..security_info.header_size as usize)
        .and_then(|info| info.get(PAGES..)?.get(..PAGE_LEN.checked_mul(security_info.page_descriptor_count as usize)?));
    let Some(table) = table else { return Err(malformed) };

    let small = security_info.image_info.image_flags.contains(ImageFlags::SMALL_PAGES);
    let page_size = if small { 0x1000 } else { 0x1_0000 };
    let count = table.as_chunks::<PAGE_LEN>().0.iter().map(|page| u64::from(read_word(page) >> 4)).sum::<u64>();
    let image_len = u64::from(security_info.image_size);
    if image_len > MAX_IMAGE_LEN || count != image_len.div_ceil(page_size) {
        return Err(malformed);
    }

    Ok(())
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
    use xex2::builder::BoundingPath;
    use xex2::builder::Xex2Builder;
    use xex2::hashes::compute_import_table_hash;
    use xex2::hashes::verify_headers;
    use xex2::opt::ModuleFlags;
    use xex2::opt::ResourceEntry;
    use xex2::opt::ResourceName;
    use xex2::opt::TlsInfo;
    use xex2::page_descriptors::verify_chain;

    use super::*;

    const BASE: u32 = 0x8800_0000;
    const TO: u32 = 0x8900_0000;
    const IMAGE_LEN: usize = 0x2_0000;
    /// Offsets in the image: import slots, the export table and the base
    /// relocations of the linker.
    const SLOTS: u32 = 0x1_0100;
    const EXPORTS: u32 = 0x1_0200;
    const BLOCK: u32 = 0x1_8000;
    /// The directory entry of the base relocations.
    const BLOCK_DIRECTORY: usize = 0x80 + 24 + 96 + 5 * 8;

    /// Offsets of the fields of `image` that the relocations are found by: the
    /// PE header's position and counts, the base, the directory, the section
    /// and the block.
    const PE_PLACES: [usize; 14] = [
        0x3C,
        0x84,
        0x94,
        0xB4,
        BLOCK_DIRECTORY,
        BLOCK_DIRECTORY + 4,
        0x178 + 12,
        0x178 + 16,
        0x178 + 20,
        BLOCK as usize,
        BLOCK as usize + 4,
        BLOCK as usize + 6,
        BLOCK as usize + 8,
        0x1_0000,
    ];

    /// A PE image with one section of code, which starts with its own address
    /// and has the base relocation of that address.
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
        // The section with the page offset, a HIGHLOW entry and padding.
        write(BLOCK_DIRECTORY, &BLOCK.to_le_bytes());
        write(BLOCK_DIRECTORY + 4, &12u32.to_le_bytes());
        write(BLOCK as usize, &0x1_0000u32.to_le_bytes());
        write(BLOCK as usize + 4, &12u32.to_le_bytes());
        write(BLOCK as usize + 8, &0x3000u16.to_le_bytes());
        for (field, value) in [(8, 0x1_0000), (12, 0x1_0000), (16, 0x1_0000), (20, 0x1_0000), (36, CODE)] {
            write(SECTION + field, &u32::to_le_bytes(value));
        }

        image
    }

    fn builder() -> Xex2Builder {
        // Addresses by copies of a parsed one: xex2 does not export the type.
        let xex = Xex2Builder::new(image()).build().unwrap();
        let mut base = Xex2::parse(&xex).unwrap().security_info.image_info.load_address;
        base.0 = BASE;
        let mut code = base;
        code.0 += 0x1_0000;
        let mut exports = base;
        exports.0 += EXPORTS;
        let imports = ["xboxkrnl.exe", "xam.xex"].map(|name| ImportLibrary {
            name: name.to_owned(),
            digest: Default::default(),
            import_id: 1,
            version: 0u32.into(),
            version_min: 0u32.into(),
            records: vec![BASE + SLOTS, BASE + SLOTS + 4],
        });

        Xex2Builder::new(image())
            .load_address(base)
            .entry_point(code)
            .module_flags(ModuleFlags::TITLE | ModuleFlags::DLL)
            .bounding_path(BoundingPath::new("game:\\module.xex").unwrap())
            .export_table(exports)
            .imports(imports.into())
            .tls_info(TlsInfo { slot_count: 4, raw_data_address: BASE + SLOTS, data_size: 4, raw_data_size: 4 })
            .resources(vec![ResourceEntry { name: ResourceName::new("data").unwrap(), address: code, size: 0x10 }])
    }

    fn relocatable() -> Vec<u8> {
        attach(&builder().build().unwrap(), vec![Relocation::big(0x1_0000)]).unwrap()
    }

    /// Mutated files for the checks alone, and for whole runs, which sign.
    const MUTATIONS: usize = 5000;
    const SIGNED_MUTATIONS: usize = 30;

    fn data(xex: &[u8], key: OptionalHeaderKey) -> usize {
        data_of(xex, key as u32)
    }

    /// The position in `xex` of the data of the optional header `key`.
    fn data_of(xex: &[u8], key: u32) -> usize {
        let entry = (DIRECTORY..).step_by(DIRECTORY_ENTRY_LEN).find(|at| read_word(&xex[*at..]) == key);
        read_word(&xex[entry.unwrap() + 4..]) as usize
    }

    #[test]
    fn a_move_and_the_move_back_leave_the_module() {
        let xex = relocatable();

        let moved = rebase(&xex, TO).unwrap();

        let resources = data(&moved, OptionalHeaderKey::ResourceInfo);
        assert_eq!(read_word(&moved[resources + 4 + 8..]), TO + 0x1_0000);
        let moved_image = Xex2::parse(&moved).unwrap().extract_basefile(&moved).unwrap();
        assert_eq!(read_word(&moved_image[0x1_0000..]), TO + 0x1_0000);
        assert_eq!(image_base_offset(&moved_image).map(|at| moved_image[at as usize + 3]), Some(0x89));
        assert_eq!(rebase(&moved, BASE).unwrap(), xex);
    }

    #[test]
    fn the_headers_take_no_more_units_than_they_fill() {
        let xex = builder().build().unwrap();
        assert_eq!(read_word(&xex[DATA_OFFSET..]), 0x1000);

        let relocatable = relocatable();

        assert_eq!(read_word(&relocatable[DATA_OFFSET..]), 0x800);
        assert_eq!(relocatable[0x800..], xex[0x1000..]);
    }

    #[test]
    fn a_malformed_resource_table_is_refused() {
        let xex = relocatable();
        let resources = data(&xex, OptionalHeaderKey::ResourceInfo);

        for len in [0, 1, 3, 4 + 15] {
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
            // An optional header overlaps the directory or ends behind the headers.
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

    #[test]
    fn an_export_table_outside_the_image_is_refused() {
        let xex = builder().build().unwrap();
        let field = read_word(&xex[SECURITY_OFFSET..]) as usize + EXPORT_TABLE_ADDRESS;

        // The first one is where its image base would wrap to the image's start.
        for address in [BASE - 0x22, BASE - 4, BASE + IMAGE_LEN as u32 - 0x20, 0xFFFF_FFFC] {
            let mut xex = xex.clone();
            write_word(&mut xex[field..], address);
            assert!(attach(&xex, Vec::new()).is_err(), "{address:#x}");
        }
    }

    #[test]
    fn a_header_that_ends_with_zeros_keeps_them() {
        // The path behind the security info, as ImageXex may place it.
        let mut xex = builder().build().unwrap();
        let path = data(&xex, OptionalHeaderKey::BoundingPath);
        let len = read_word(&xex[path..]) as usize;
        let end = Headers::parse(&xex).unwrap().end.next_multiple_of(4);
        let bytes = xex[path..path + len].to_vec();
        assert!(bytes.ends_with(&[0]) && end + len <= read_word(&xex[DATA_OFFSET..]) as usize);
        xex[path..path + len].fill(0);
        xex[end..end + len].copy_from_slice(&bytes);
        let entry = (DIRECTORY..).step_by(DIRECTORY_ENTRY_LEN).find(|at| read_word(&xex[at + 4..]) as usize == path);
        write_word(&mut xex[entry.unwrap() + 4..], end as u32);
        sign_headers(&mut xex).unwrap();

        let relocatable = attach(&xex, vec![Relocation::big(0x1_0000)]).unwrap();

        let path = data(&relocatable, OptionalHeaderKey::BoundingPath);
        assert_eq!(relocatable[path..path + len], bytes);
        assert!(read_word(&relocatable[data_of(&relocatable, HEADER_KEY)..]) > 4);
        rebase(&relocatable, TO).unwrap();
    }

    /// Changes to a file, the same in every run.
    struct Mutator {
        state: u64,
    }

    impl Mutator {
        fn below(&mut self, limit: usize) -> usize {
            // xorshift64
            self.state ^= self.state << 13;
            self.state ^= self.state >> 7;
            self.state ^= self.state << 17;
            (self.state % limit as u64) as usize
        }

        /// Change one to three words of `file`, each at one of `places`, to a
        /// value near a limit or near the old one.
        fn mutate(&mut self, file: &mut [u8], places: &[usize]) {
            for _ in 0..=self.below(3) {
                let at = places[self.below(places.len())];
                let old = read_word(&file[at..]);
                let near = [1, 2, 4, 8, 0x1000, 0x1_0000][self.below(6)];
                let value = match self.below(6) {
                    0 => [0, 1, 7, 8, 9, 0x7FFF_FFFF, 0x8000_0000, 0xFFFF_FFFF][self.below(8)],
                    1 => (file.len() as u32).wrapping_sub(near),
                    2 => old.wrapping_add(near),
                    3 => old.wrapping_sub(near),
                    4 => old ^ 1 << self.below(32),
                    _ => read_word(&file[places[self.below(places.len())]..]),
                };
                write_word(&mut file[at..], value);
            }
        }
    }

    /// Fail unless the console accepts the headers of `xex`.
    fn check_headers(xex: &[u8]) -> Xex2 {
        let parsed = parse(xex).unwrap();
        verify_headers(xex, &parsed).unwrap();
        assert_eq!(directory_shift(&parsed, xex, 0).unwrap(), 0);

        parsed
    }

    /// The even offsets of the headers of `xex`.
    fn header_words(xex: &[u8]) -> Vec<usize> {
        (0..Headers::parse(xex).unwrap().end - 4).step_by(2).collect()
    }

    #[test]
    fn mutated_files_do_not_panic() {
        let xex = relocatable();
        let headers = &xex[..read_word(&xex[DATA_OFFSET..]) as usize];
        let header_places = header_words(&xex);
        let parsed = parse(&xex).unwrap();
        let image = parsed.extract_basefile(&xex).unwrap();
        let mut mutator = Mutator { state: 0x0004_0006 };
        let (mut moved_count, mut linked_count) = (0, 0);

        for _ in 0..MUTATIONS {
            let mut headers = headers.to_vec();
            mutator.mutate(&mut headers, &header_places);
            if let Ok(parsed) = parse(&headers) {
                let fits = directory_shift(&parsed, &headers, 0).is_ok();
                moved_count += usize::from(fits && move_headers(&mut headers, &parsed, TO - BASE).is_ok());
            }

            let mut pe = image.clone();
            mutator.mutate(&mut pe, &PE_PLACES);
            let linked = pe_relocations(&parsed, &image, &pe);
            linked_count += usize::from(linked.and_then(|linked| image_relocations(&parsed, &image, linked)).is_ok());
        }

        assert!((1..MUTATIONS).contains(&moved_count), "{moved_count}");
        assert!((1..MUTATIONS).contains(&linked_count), "{linked_count}");
    }

    #[test]
    fn a_mutated_module_is_refused_or_moves_to_a_valid_one() {
        let xex = relocatable();
        let places = header_words(&xex);
        let mut mutator = Mutator { state: 0x5852_52FF };
        let mut moved_count = 0;

        for _ in 0..SIGNED_MUTATIONS {
            let mut xex = xex.clone();
            mutator.mutate(&mut xex, &places);
            if sign_headers(&mut xex).is_err() {
                continue;
            }
            if let Ok(Some(aligned)) = align_imports(&xex) {
                check_headers(&aligned);
            }
            let Ok(moved) = rebase(&xex, TO) else { continue };
            moved_count += 1;

            let parsed = check_headers(&moved);
            let image_info = &parsed.security_info.image_info;
            assert_eq!(image_info.load_address.0, TO);
            if let Some(hash) = compute_import_table_hash(&parsed.header) {
                assert_eq!(*image_info.import_table_hash, *hash);
            }
            let image = parsed.extract_basefile(&moved).unwrap();
            verify_chain(&image, &parsed.header, &parsed.security_info, &moved).unwrap();
            let from = Xex2::parse(&xex).unwrap().security_info.image_info.load_address.0;
            assert_eq!(rebase(&rebase(&moved, from).unwrap(), TO).unwrap(), moved);
        }

        assert!((1..SIGNED_MUTATIONS).contains(&moved_count), "{moved_count}");
    }

    #[test]
    fn a_mutated_file_of_the_sdk_is_refused_or_gives_a_valid_module() {
        let xex = builder().build().unwrap();
        let pe = image();
        let xex_places = header_words(&xex);
        let mut mutator = Mutator { state: 0x0001_03FF };
        let mut attached_count = 0;

        for index in 0..SIGNED_MUTATIONS {
            let (mut xex, mut pe) = (xex.clone(), pe.clone());
            if index % 2 == 0 {
                mutator.mutate(&mut xex, &xex_places);
                if sign_headers(&mut xex).is_err() {
                    continue;
                }
            } else {
                mutator.mutate(&mut pe, &PE_PLACES);
            }
            let Ok(attached) = attach_pe(&xex, &pe) else { continue };
            attached_count += 1;

            let parsed = check_headers(&attached);
            let Some(OptionalHeaderValue::Data(fields)) = parsed.header.optional_headers.get(&HEADER_KEY) else {
                panic!("no relocation header");
            };
            decode(fields, parsed.extract_basefile(&attached).unwrap().len()).unwrap();
        }

        assert!((1..SIGNED_MUTATIONS).contains(&attached_count), "{attached_count}");
    }
}
