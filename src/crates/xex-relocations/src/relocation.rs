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

const FIELD_LEN: usize = 2;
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

/// The fields of one image: sorted by offset, all inside the image, and no two
/// with a byte in common.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relocations {
    fields: Vec<Relocation>,
}

impl Relocations {
    /// `fields` of an image of `image_len` bytes, in any order.
    pub fn new(mut fields: Vec<Relocation>, image_len: usize) -> Result<Self> {
        fields.sort_unstable();
        if let Some(last) = fields.last()
            && last.offset as usize + FIELD_LEN > image_len
        {
            return Err(RelocationError::OutsideImage { offset: last.offset });
        }

        match fields.windows(2).find(|pair| (pair[1].offset - pair[0].offset) < FIELD_LEN as u32) {
            Some(pair) => Err(RelocationError::Overlap { first: pair[0].offset, second: pair[1].offset }),
            None => Ok(Self { fields }),
        }
    }

    /// Add `step`, the upper half of the distance of a move, to every field of
    /// the image. Panics when `image` is shorter than the length that the
    /// fields were checked for.
    pub fn apply(&self, image: &mut [u8], step: u16) {
        for relocation in &self.fields {
            let field = &mut image[relocation.offset as usize..][..FIELD_LEN];
            let value = [field[0], field[1]];
            let moved = match relocation.order {
                FieldOrder::Big => u16::from_be_bytes(value).wrapping_add(step).to_be_bytes(),
                FieldOrder::Little => u16::from_le_bytes(value).wrapping_add(step).to_le_bytes(),
            };
            field.copy_from_slice(&moved);
        }
    }
}

/// The header data of `relocations`.
pub(crate) fn encode(relocations: &Relocations) -> Vec<u8> {
    let page = |relocation: &Relocation| relocation.offset / PAGE_SIZE;

    let mut data = vec![0; 4];
    for block in relocations.fields.chunk_by(|first, second| page(first) == page(second)) {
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

/// The relocations of the header data `data`, of an image of `image_len` bytes.
pub(crate) fn decode(data: &[u8], image_len: usize) -> Result<Relocations> {
    let malformed = |offset| RelocationError::MalformedHeader { offset };
    let word = |offset: usize| {
        let bytes = data.get(offset..).and_then(|rest| rest.first_chunk::<4>()).ok_or(malformed(offset))?;
        Ok(u32::from_be_bytes(*bytes))
    };

    let mut fields = Vec::new();
    let mut block = 4;
    while block < data.len() {
        let page = word(block)?;
        let end = block.checked_add(word(block + 4)? as usize).ok_or(malformed(block))?;
        let entries = data.get(block + BLOCK_HEADER_LEN..end).ok_or(malformed(block))?;
        let (entries, []) = entries.as_chunks::<2>() else {
            return Err(malformed(block));
        };

        for entry in entries {
            let entry = u16::from_be_bytes(*entry);
            let offset = page.checked_add(u32::from(entry & 0xFFF)).ok_or(malformed(block))?;
            match entry >> TYPE_SHIFT {
                // Fills the block.
                TYPE_PAD => {}
                TYPE_BIG_ENDIAN => fields.push(Relocation::big(offset)),
                TYPE_LITTLE_ENDIAN => fields.push(Relocation::little(offset)),
                _ => return Err(malformed(block)),
            }
        }
        block = end;
    }

    Relocations::new(fields, image_len)
}

#[cfg(test)]
mod tests {
    use super::*;

    const IMAGE_LEN: usize = 0x2000;

    fn relocations(fields: &[Relocation]) -> Relocations {
        Relocations::new(fields.to_vec(), IMAGE_LEN).unwrap()
    }

    #[test]
    fn header_has_a_padded_block_per_page() {
        let relocations = relocations(&[Relocation::big(0x1800), Relocation::little(0x76), Relocation::big(0x1002)]);

        let data = encode(&relocations);

        assert_eq!(
            data,
            [
                0, 0, 0, 0x1C, // size
                0, 0, 0, 0, 0, 0, 0, 0x0C, 0x20, 0x76, 0, 0, // page 0: one entry and padding
                0, 0, 0x10, 0, 0, 0, 0, 0x0C, 0x10, 0x02, 0x18, 0x00, // page 1: two entries
            ]
        );
        assert_eq!(decode(&data, IMAGE_LEN).unwrap(), relocations);
    }

    #[test]
    fn a_block_beyond_the_header_is_malformed() {
        let mut data = encode(&relocations(&[Relocation::big(0x1002)]));
        data.truncate(data.len() - 2);

        assert!(matches!(decode(&data, IMAGE_LEN), Err(RelocationError::MalformedHeader { offset: 4 })));
    }

    #[test]
    fn a_block_with_half_an_entry_is_malformed() {
        let data = [0, 0, 0, 15, 0, 0, 0x10, 0, 0, 0, 0, 11, 0x10, 0x02, 0];

        assert!(matches!(decode(&data, IMAGE_LEN), Err(RelocationError::MalformedHeader { offset: 4 })));
    }

    #[test]
    fn a_header_with_a_field_twice_or_outside_is_refused() {
        // Two fields at 0x1002, and one whose second byte is behind the image.
        let twice = [0, 0, 0, 16, 0, 0, 0x10, 0, 0, 0, 0, 12, 0x10, 0x02, 0x10, 0x02];
        let outside = [0, 0, 0, 16, 0, 0, 0x10, 0, 0, 0, 0, 12, 0x1F, 0xFF, 0, 0];

        assert!(matches!(decode(&twice, IMAGE_LEN), Err(RelocationError::Overlap { first: 0x1002, second: 0x1002 })));
        assert!(matches!(decode(&outside, IMAGE_LEN), Err(RelocationError::OutsideImage { offset: 0x1FFF })));
    }

    #[test]
    fn a_move_changes_only_the_upper_halves() {
        let mut image = vec![0x98, 0x01, 0xFF, 0xF0, 0x00, 0x00, 0x00, 0x98];

        let fields = vec![Relocation::big(0), Relocation::little(6)];
        Relocations::new(fields, image.len()).unwrap().apply(&mut image, 0x0123);

        assert_eq!(image, [0x99, 0x24, 0xFF, 0xF0, 0x00, 0x00, 0x23, 0x99]);
    }

    #[test]
    fn fields_that_share_a_byte_are_refused() {
        let fields = vec![Relocation::big(0x1003), Relocation::big(0x1002)];

        assert!(matches!(
            Relocations::new(fields, IMAGE_LEN),
            Err(RelocationError::Overlap { first: 0x1002, second: 0x1003 })
        ));
    }
}
