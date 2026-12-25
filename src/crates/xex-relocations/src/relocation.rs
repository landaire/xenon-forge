//! The fields of an image that change with its load address, and the header
//! data that lists them.
//!
//! Load addresses are multiples of 64 KB, so the low half of an address never
//! changes and a move adds the same number, the upper half of the distance, to
//! 16-bit fields: the upper half of an address word and the immediate of
//! `lis`, with or without the carry of a signed low half.
//!
//! The header data is big-endian: its size in bytes, then one block per 4 KB
//! page of the image that has fields. A block is the offset of the page in the
//! image, the size of the block with these 8 bytes, and 16-bit entries of
//! `type << 12 | offset in the page`. Type 1 is a big-endian field and type 2
//! a little-endian one, which only the PE header has. A zero entry pads a
//! block to a multiple of 4 bytes.

use crate::error::RelocationError;

/// `XRR` and the size class of data that starts with its size.
pub const HEADER_KEY: u32 = 0x5852_52FF;

const PAGE_SIZE: u32 = 0x1000;
const BLOCK_HEADER_LEN: usize = 8;
const TYPE_SHIFT: u16 = 12;
const TYPE_PAD: u16 = 0;
const TYPE_BIG_ENDIAN: u16 = 1;
const TYPE_LITTLE_ENDIAN: u16 = 2;

type Result<T, E = RelocationError> = std::result::Result<T, E>;

/// The byte order of a relocated 16-bit field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FieldOrder {
    Big,
    Little,
}

/// A 16-bit field, at `offset` in the image, that moves with the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Relocation {
    pub offset: u32,
    pub order: FieldOrder,
}

impl Relocation {
    /// The upper half of an address in the big-endian code or data at `offset`.
    pub fn big(offset: u32) -> Self {
        Self { offset, order: FieldOrder::Big }
    }

    pub(crate) fn little(offset: u32) -> Self {
        Self { offset, order: FieldOrder::Little }
    }
}

/// Sort `relocations` by offset, and fail when two fields share a byte.
pub(crate) fn sort(relocations: &mut [Relocation]) -> Result<()> {
    relocations.sort_unstable();

    match relocations.windows(2).find(|pair| pair[1].offset - pair[0].offset < 2) {
        Some(pair) => Err(RelocationError::Overlap { first: pair[0].offset, second: pair[1].offset }),
        None => Ok(()),
    }
}

/// Add `step`, the upper half of the distance of a move, to every field.
pub fn apply(image: &mut [u8], relocations: &[Relocation], step: u16) -> Result<()> {
    for relocation in relocations {
        let offset = relocation.offset;
        let field = image
            .get_mut(offset as usize..)
            .and_then(|rest| rest.first_chunk_mut::<2>())
            .ok_or(RelocationError::OutsideImage { offset })?;

        *field = match relocation.order {
            FieldOrder::Big => u16::from_be_bytes(*field).wrapping_add(step).to_be_bytes(),
            FieldOrder::Little => u16::from_le_bytes(*field).wrapping_add(step).to_le_bytes(),
        };
    }

    Ok(())
}

/// The header data of `relocations`, which are sorted by offset.
pub(crate) fn encode(relocations: &[Relocation]) -> Vec<u8> {
    let page = |relocation: &Relocation| relocation.offset / PAGE_SIZE;

    let mut data = vec![0; 4];
    for block in relocations.chunk_by(|first, second| page(first) == page(second)) {
        let entry_count = block.len().next_multiple_of(2);
        let block_len = BLOCK_HEADER_LEN + entry_count * 2;
        data.extend_from_slice(&(page(&block[0]) * PAGE_SIZE).to_be_bytes());
        data.extend_from_slice(&(block_len as u32).to_be_bytes());

        for relocation in block {
            let entry_type = match relocation.order {
                FieldOrder::Big => TYPE_BIG_ENDIAN,
                FieldOrder::Little => TYPE_LITTLE_ENDIAN,
            };
            let entry = entry_type << TYPE_SHIFT | (relocation.offset % PAGE_SIZE) as u16;
            data.extend_from_slice(&entry.to_be_bytes());
        }
        data.resize(data.len().next_multiple_of(4), 0);
    }

    let len = data.len() as u32;
    data[..4].copy_from_slice(&len.to_be_bytes());

    data
}

/// The relocations of the header data `data`.
pub(crate) fn decode(data: &[u8]) -> Result<Vec<Relocation>> {
    let malformed = |offset| RelocationError::MalformedHeader { offset };
    let word = |offset: usize| {
        let bytes = data.get(offset..).and_then(|rest| rest.first_chunk::<4>()).ok_or(malformed(offset))?;
        Ok(u32::from_be_bytes(*bytes))
    };

    let mut relocations = Vec::new();
    let mut block = 4;
    while block < data.len() {
        let page = word(block)?;
        let end = block.checked_add(word(block + 4)? as usize).ok_or(malformed(block))?;
        let entries = data.get(block + BLOCK_HEADER_LEN..end).ok_or(malformed(block))?;

        for entry in entries.as_chunks::<2>().0 {
            let entry = u16::from_be_bytes(*entry);
            let offset = page.checked_add(u32::from(entry & 0xFFF)).ok_or(malformed(block))?;
            match entry >> TYPE_SHIFT {
                // Fills the block.
                TYPE_PAD => {}
                TYPE_BIG_ENDIAN => relocations.push(Relocation::big(offset)),
                TYPE_LITTLE_ENDIAN => relocations.push(Relocation::little(offset)),
                _ => return Err(malformed(block)),
            }
        }
        block = end;
    }

    Ok(relocations)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_has_a_padded_block_per_page() {
        let relocations = [Relocation::little(0x76), Relocation::big(0x1002), Relocation::big(0x1800)];

        let data = encode(&relocations);

        assert_eq!(
            data,
            [
                0, 0, 0, 0x1C, // size
                0, 0, 0, 0, 0, 0, 0, 0x0C, 0x20, 0x76, 0, 0, // page 0: one entry and padding
                0, 0, 0x10, 0, 0, 0, 0, 0x0C, 0x10, 0x02, 0x18, 0x00, // page 1: two entries
            ]
        );
        assert_eq!(decode(&data).unwrap(), relocations);
    }

    #[test]
    fn a_block_beyond_the_header_is_malformed() {
        let mut data = encode(&[Relocation::big(0x1002)]);
        data.truncate(data.len() - 2);

        assert!(matches!(decode(&data), Err(RelocationError::MalformedHeader { offset: 4 })));
    }

    #[test]
    fn a_move_changes_only_the_upper_halves() {
        let mut image = vec![0x98, 0x01, 0xFF, 0xF0, 0x00, 0x00, 0x00, 0x98];

        apply(&mut image, &[Relocation::big(0), Relocation::little(6)], 0x0123).unwrap();

        assert_eq!(image, [0x99, 0x24, 0xFF, 0xF0, 0x00, 0x00, 0x23, 0x99]);
    }

    #[test]
    fn fields_that_share_a_byte_are_refused() {
        let mut fields = [Relocation::big(0x1003), Relocation::big(0x1002)];

        assert!(matches!(sort(&mut fields), Err(RelocationError::Overlap { first: 0x1002, second: 0x1003 })));
    }
}
