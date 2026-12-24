//! The relocations of a linked ELF, which `--emit-relocs` keeps in it.
//!
//! The linker has applied them already. Each one names a field and what the
//! field refers to, so the fields that hold an address of the image follow from
//! one link. Every address is computed again and compared with the field, so a
//! relocation that is not understood fails the link instead of the module.

mod error;

use std::ops::Range;

use object::Object;
use object::ObjectSection;
use object::ObjectSymbol;
use object::RelocationFlags;
use object::RelocationTarget;
use object::SymbolSection;
use object::elf;

use xex_relocations::Relocation;

use crate::elf::is_allocated;
use crate::elf::is_record_section;
use crate::exports::EXPORT_SECTION;
use crate::imports::IMPORT_LIBRARY_SECTION;
use crate::imports::THUNK_SECTION;
use crate::imports::VARIABLE_LIBRARY_SECTION;
use crate::imports::VARIABLE_SECTION;
use crate::layout::image_end;
use crate::pdata;
use crate::pe;

pub use self::error::ElfRelocationError;

type Result<T, E = ElfRelocationError> = std::result::Result<T, E>;

/// How a relocation field holds the value of its target.
enum Field {
    /// The value as a word.
    Word,
    /// The upper half of the value, plus the carry of a signed lower half.
    HighAdjusted,
    /// The upper half of the value.
    High,
    /// The lower half of the value, which no move changes.
    Low,
    /// A branch relative to its own address.
    Branch,
    /// Another distance within the image.
    Relative,
}

impl Field {
    fn from_type(r_type: u32, va: u32) -> Result<Option<Self>> {
        let field = match r_type {
            elf::R_PPC_NONE => return Ok(None),
            elf::R_PPC_ADDR32 | elf::R_PPC_UADDR32 => Self::Word,
            elf::R_PPC_ADDR16_HA => Self::HighAdjusted,
            elf::R_PPC_ADDR16_HI => Self::High,
            elf::R_PPC_ADDR16_LO | elf::R_PPC64_ADDR16_LO_DS => Self::Low,
            elf::R_PPC_REL24 | elf::R_PPC_PLTREL24 | elf::R_PPC_LOCAL24PC => Self::Branch,
            elf::R_PPC_REL14
            | elf::R_PPC_REL14_BRTAKEN
            | elf::R_PPC_REL14_BRNTAKEN
            | elf::R_PPC_REL32
            | elf::R_PPC_REL16
            | elf::R_PPC_REL16_LO
            | elf::R_PPC_REL16_HI
            | elf::R_PPC_REL16_HA => Self::Relative,
            _ => return Err(ElfRelocationError::UnsupportedElfType { r_type, va }),
        };

        Ok(Some(field))
    }
}

/// What a relocation refers to.
struct Target {
    value: u32,
    /// Whether the value is an address of the image rather than a constant.
    moves: bool,
}

/// The fields of the loaded sections of `elf`, linked at `base`, that move
/// with the image. The import sections are left out: xex-link and the loader
/// write them. The function table counts as sorted (`pdata`).
pub fn elf_relocations(elf: &object::File, sections: &[pe::Section], base: u32) -> Result<Vec<Relocation>> {
    const RECORD_SECTIONS: [&str; 5] =
        [EXPORT_SECTION, IMPORT_LIBRARY_SECTION, VARIABLE_LIBRARY_SECTION, THUNK_SECTION, VARIABLE_SECTION];

    let end = base + image_end(sections);
    let mut has_relocations = false;
    let mut fields = Vec::new();

    for section in elf.sections().filter(is_allocated) {
        has_relocations |= section.relocations().next().is_some();
        let name = section.name().unwrap_or_default();
        if RECORD_SECTIONS.into_iter().any(|record| is_record_section(name, record)) {
            continue;
        }

        let moved = section_relocations(elf, &section, base..end)?;
        if name.starts_with(pdata::SECTION) {
            check_function_table(section.address() as u32, section.size() as u32, &moved)?;
        }
        fields.extend(moved.into_iter().map(|va| Relocation::big(va - base)));
    }

    if !has_relocations {
        return Err(ElfRelocationError::NoElfRelocations);
    }

    Ok(fields)
}

/// The addresses of the fields of `section` that move with the image, which
/// covers the addresses `image`.
fn section_relocations<'data>(
    elf: &object::File,
    section: &impl ObjectSection<'data>,
    image: Range<u32>,
) -> Result<Vec<u32>> {
    let start = section.address() as u32;
    let data = section.data().unwrap_or_default();

    let mut moved = Vec::new();
    for (address, relocation) in section.relocations() {
        let va = address as u32;
        let RelocationFlags::Elf { r_type } = relocation.flags() else {
            continue;
        };
        let Some(field) = Field::from_type(r_type, va)? else {
            continue;
        };
        let target = target(elf, relocation.target(), va, &image)?;
        let value = target.value.wrapping_add(relocation.addend() as u32);

        let offset = va.wrapping_sub(start) as usize;
        let bytes = data.get(offset..).unwrap_or_default();
        let outside = ElfRelocationError::OutsideSection { va };
        let (expected, actual) = match field {
            Field::Word => (value, bytes.first_chunk::<4>().map(|word| u32::from_be_bytes(*word)).ok_or(outside)?),
            Field::HighAdjusted | Field::High => {
                let carry = if matches!(field, Field::HighAdjusted) { 0x8000 } else { 0 };
                let half = bytes.first_chunk::<2>().map(|half| u16::from_be_bytes(*half)).ok_or(outside)?;
                (value.wrapping_add(carry) >> 16, u32::from(half))
            }
            Field::Branch => {
                let word = bytes.first_chunk::<4>().map(|word| u32::from_be_bytes(*word)).ok_or(outside)?;
                check_branch(va, word, &target, value)?;
                continue;
            }
            // Neither changes when the whole image moves.
            Field::Low | Field::Relative => continue,
        };

        if actual != expected {
            return Err(ElfRelocationError::UnexpectedField { va, expected, actual });
        }
        if target.moves {
            moved.push(va);
        }
    }

    Ok(moved)
}

fn target(elf: &object::File, target: RelocationTarget, va: u32, image: &Range<u32>) -> Result<Target> {
    let index = match target {
        RelocationTarget::Symbol(index) => index,
        RelocationTarget::Absolute => return Ok(Target { value: 0, moves: false }),
        _ => return Err(ElfRelocationError::BadSymbol { va }),
    };
    let symbol = elf.symbol_by_index(index).map_err(|_| ElfRelocationError::BadSymbol { va })?;
    let value = symbol.address() as u32;

    let moves = match symbol.section() {
        // A weak symbol without a definition is zero at every address.
        SymbolSection::Undefined => false,
        SymbolSection::Absolute if image.contains(&value) => {
            let name = symbol.name().unwrap_or_default().to_string();
            return Err(ElfRelocationError::AbsoluteAddress { va, name, value });
        }
        SymbolSection::Absolute => false,
        _ => true,
    };

    Ok(Target { value, moves })
}

/// Fails when the branch `word` at `va` does not go to `expected` itself: the
/// linker keeps no relocations of the code that it adds for distant targets.
fn check_branch(va: u32, word: u32, target: &Target, expected: u32) -> Result<()> {
    // The displacement of `b` and `bl`, a signed 26-bit number.
    let displacement = ((word & 0x03FF_FFFC) << 6) as i32 >> 6;

    if target.moves && va.wrapping_add_signed(displacement) != expected {
        return Err(ElfRelocationError::LinkerThunk { va, expected });
    }

    Ok(())
}

/// Fails unless the fields that move, `moved`, are the first word of every
/// entry of the function table. Sorting the entries then leaves the set as it
/// is.
fn check_function_table(start: u32, len: u32, moved: &[u32]) -> Result<()> {
    let mut addresses = moved.to_vec();
    addresses.sort_unstable();

    let entries = (start..start + len).step_by(pdata::ENTRY_LEN);
    if let Some((va, _)) = entries.clone().zip(&addresses).find(|(entry, address)| entry != *address) {
        return Err(ElfRelocationError::UnrelocatedFunction { va });
    }
    if let Some(va) = entries.clone().nth(addresses.len()) {
        return Err(ElfRelocationError::UnrelocatedFunction { va });
    }
    if let Some(va) = addresses.get(entries.len()) {
        return Err(ElfRelocationError::OutsideSection { va: *va });
    }

    Ok(())
}
