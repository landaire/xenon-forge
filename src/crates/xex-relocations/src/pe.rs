//! The base relocations (`.reloc`) of a PE file for the console.
//!
//! The linker of the Xbox 360 SDK writes them for a module linked without
//! /FIXED. ImageXex may move the module to another address with them, and
//! leaves them out of the XEX. So they are read from the PE file and checked
//! against the image of the XEX.

use xex2::Xex2;

use crate::error::RelocationError;
use crate::relocation::Relocation;
use crate::xex::import_libraries;

/// The type in the upper four bits of an entry (`IMAGE_REL_BASED_*`).
mod kind {
    pub const ABSOLUTE: u16 = 0;
    /// The immediate of `lis`, the upper half of an address.
    pub const HIGH: u16 = 1;
    /// The immediate of an instruction, the lower half of an address.
    pub const LOW: u16 = 2;
    /// An address word.
    pub const HIGHLOW: u16 = 3;
    /// The immediate of `lis` with the carry of a signed lower half, which
    /// the next entry holds.
    pub const HIGHADJ: u16 = 4;
}

/// Offset of an instruction's immediate.
const IMMEDIATE: u32 = 2;

type Result<T, E = RelocationError> = std::result::Result<T, E>;

/// The parts of a PE file that say how it is laid out in memory.
struct PeFile<'data> {
    data: &'data [u8],
    image_base: u32,
    sections: Vec<Section>,
    relocations: (u32, u32),
}

struct Section {
    rva: u32,
    raw_size: u32,
    raw_offset: u32,
}

impl<'data> PeFile<'data> {
    fn parse(data: &'data [u8]) -> Option<Self> {
        const SECTION_COUNT: usize = 6;
        const OPTIONAL_HEADER_SIZE: usize = 20;
        const OPTIONAL_HEADER: usize = 24;
        const RELOCATION_DIRECTORY: usize = OPTIONAL_HEADER + 96 + 5 * 8;
        const SECTION_HEADER_LEN: usize = 40;

        let half = |at: usize| Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?));
        let word = |at: usize| Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?));

        let header = word(0x3C)? as usize;
        if data.get(header..header.checked_add(4)?)? != b"PE\0\0" {
            return None;
        }
        let table = header + OPTIONAL_HEADER + usize::from(half(header + OPTIONAL_HEADER_SIZE)?);
        let sections = (0..usize::from(half(header + SECTION_COUNT)?))
            .map(|index| {
                let section = table + index * SECTION_HEADER_LEN;
                Some(Section {
                    rva: word(section + 12)?,
                    raw_size: word(section + 16)?,
                    raw_offset: word(section + 20)?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        let relocations = (word(header + RELOCATION_DIRECTORY)?, word(header + RELOCATION_DIRECTORY + 4)?);
        let image_base = word(image_base_offset(data)? as usize)?;

        Some(Self { data, image_base, sections, relocations })
    }

    /// The file's bytes of `len` bytes at image offset `rva`.
    fn bytes(&self, rva: u32, len: u32) -> Option<&'data [u8]> {
        let section = self
            .sections
            .iter()
            .find(|section| rva.checked_sub(section.rva).is_some_and(|offset| offset < section.raw_size))?;
        let start = section.raw_offset.checked_add(rva - section.rva)? as usize;

        self.data.get(start..start.checked_add(len as usize)?)
    }
}

/// The offset of the `ImageBase` field of a PE32 image, `None` without a PE
/// header.
pub(crate) fn image_base_offset(image: &[u8]) -> Option<u32> {
    const LFANEW: usize = 0x3C;
    const IMAGE_BASE: usize = 4 + 20 + 28;

    let header = u32::from_le_bytes(*image.get(LFANEW..)?.first_chunk()?) as usize;
    let is_pe = image.get(header..)?.starts_with(b"PE\0\0");

    is_pe.then_some((header + IMAGE_BASE) as u32)
}

/// The fields of `image`, the image of `xex`, that move with it, from the base
/// relocations of `pe`, the PE file that ImageXex made `xex` from. The loader
/// writes the slots and thunks of imports, so their fields are left out.
pub fn pe_relocations(xex: &Xex2, image: &[u8], pe: &[u8]) -> Result<Vec<Relocation>> {
    let file = PeFile::parse(pe).ok_or(RelocationError::NoPeHeader)?;
    let (rva, size) = file.relocations;
    if size == 0 {
        return Err(RelocationError::NoPeRelocations);
    }
    let blocks = file.bytes(rva, size).ok_or(RelocationError::MalformedPeRelocations { offset: rva })?;
    let base = xex.security_info.image_info.load_address.0;
    let records = import_libraries(xex)?.into_iter().flat_map(|library| library.records);
    let imported = import_ranges(image, base, records)?;
    // How far ImageXex moved the module.
    let step = (base.wrapping_sub(file.image_base) >> 16) as u16;

    let mut fields = Vec::new();
    for offset in address_fields(blocks, rva)? {
        if imported.iter().any(|(start, end)| (*start..*end).contains(&offset)) {
            continue;
        }

        let linked = file.bytes(offset, 2).and_then(|bytes| bytes.first_chunk::<2>());
        let expected = linked.map(|half| u16::from_be_bytes(*half).wrapping_add(step).to_be_bytes());
        let actual = image.get(offset as usize..).and_then(|rest| rest.first_chunk::<2>());
        if actual.is_none() || actual != expected.as_ref() {
            return Err(RelocationError::ImageMismatch { offset });
        }
        fields.push(Relocation::big(offset));
    }

    Ok(fields)
}

/// The image offsets of the upper halves of addresses in the relocation
/// `blocks`, which are at image offset `rva` and end with the last block.
fn address_fields(blocks: &[u8], rva: u32) -> Result<Vec<u32>> {
    const BLOCK_HEADER_LEN: usize = 8;

    let mut fields = Vec::new();
    let mut rest = blocks;
    while !rest.is_empty() {
        let position = rva.saturating_add((blocks.len() - rest.len()) as u32);
        let malformed = || RelocationError::MalformedPeRelocations { offset: position };
        let header = rest.first_chunk::<BLOCK_HEADER_LEN>().ok_or_else(malformed)?;
        let page = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        let Some((block, next)) = rest.split_at_checked(len).filter(|(block, _)| block.len() >= BLOCK_HEADER_LEN)
        else {
            return Err(malformed());
        };

        let (entries, []) = block[BLOCK_HEADER_LEN..].as_chunks::<2>() else {
            return Err(malformed());
        };

        let mut entries = entries.iter().map(|entry| u16::from_le_bytes(*entry));
        while let Some(entry) = entries.next() {
            let offset = page.checked_add(u32::from(entry & 0xFFF)).ok_or_else(malformed)?;
            let immediate = || offset.checked_add(IMMEDIATE).ok_or_else(malformed);
            match entry >> 12 {
                // Padding, and the halves that no move changes.
                kind::ABSOLUTE | kind::LOW => {}
                kind::HIGHLOW => fields.push(offset),
                kind::HIGH => fields.push(immediate()?),
                kind::HIGHADJ => {
                    entries.next().ok_or_else(malformed)?;
                    fields.push(immediate()?);
                }
                other => return Err(RelocationError::UnsupportedPeType { kind: other, offset }),
            }
        }
        rest = next;
    }

    Ok(fields)
}

/// The image offsets, start and end, of the address slots and the thunks of
/// imports, whose addresses are `records`.
fn import_ranges(image: &[u8], base: u32, records: impl IntoIterator<Item = u32>) -> Result<Vec<(u32, u32)>> {
    const SLOT_RECORD: u8 = 0;
    const SLOT_LEN: u32 = 4;
    const THUNK_RECORD: u8 = 1;
    const THUNK_LEN: u32 = 16;

    records
        .into_iter()
        .map(|va| {
            let start = va.wrapping_sub(base);
            let len = match image.get(start as usize) {
                Some(&SLOT_RECORD) => SLOT_LEN,
                Some(&THUNK_RECORD) => THUNK_LEN,
                _ => return Err(RelocationError::MalformedImports),
            };
            let end = start.checked_add(len).filter(|end| *end as usize <= image.len());

            Ok((start, end.ok_or(RelocationError::MalformedImports)?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(page: u32, entries: &[u16]) -> Vec<u8> {
        let len = 8 + entries.len() as u32 * 2;
        let mut bytes = [page.to_le_bytes(), len.to_le_bytes()].concat();
        bytes.extend(entries.iter().flat_map(|entry| entry.to_le_bytes()));
        bytes
    }

    #[test]
    fn upper_halves_of_every_kind_are_fields() {
        // The second entry of the HIGHADJ pair would be a HIGHLOW entry of
        // its own if the pair were not read together.
        let blocks = [block(0x1000, &[0x3004, 0x4010, 0x3FF0, 0x2014]), block(0x2000, &[0x1020, 0x0000])].concat();

        assert_eq!(address_fields(&blocks, 0).unwrap(), [0x1004, 0x1012, 0x2022]);
    }

    #[test]
    fn malformed_blocks_are_refused() {
        let unpaired = block(0x1000, &[0x3004, 0x4010]);
        let past_the_end = block(0xFFFF_FFFF, &[0x3001]);
        let immediate_past_the_end = block(0xFFFF_F000, &[0x1FFE]);
        for blocks in [unpaired, past_the_end, immediate_past_the_end] {
            let fields = address_fields(&blocks, 0x7000);
            assert!(matches!(fields, Err(RelocationError::MalformedPeRelocations { offset: 0x7000 })));
        }

        let mut odd = block(0x1000, &[]);
        odd[4] = 9;
        odd.push(0);
        let fields = address_fields(&odd, 0x7000);
        assert!(matches!(fields, Err(RelocationError::MalformedPeRelocations { offset: 0x7000 })));

        let tail = [block(0x1000, &[0x3004, 0x0000]), vec![0; 4]].concat();
        let fields = address_fields(&tail, 0x7000);
        assert!(matches!(fields, Err(RelocationError::MalformedPeRelocations { offset: 0x700C })));
    }

    #[test]
    fn import_records_that_are_no_slot_or_thunk_in_the_image_are_refused() {
        // A thunk at offset 0, a slot at offset 0x10, and an unknown kind.
        let mut image = vec![0; 0x14];
        image[0] = 1;
        image[4] = 2;

        let ranges = import_ranges(&image, 0x8800_0000, [0x8800_0000, 0x8800_0010]).unwrap();
        assert_eq!(ranges, [(0, 0x10), (0x10, 0x14)]);
        for record in [0x87FF_FFFC, 0x8800_0004, 0x8800_0011, 0x8800_0014] {
            let ranges = import_ranges(&image, 0x8800_0000, [record]);
            assert!(matches!(ranges, Err(RelocationError::MalformedImports)));
        }
    }
}
