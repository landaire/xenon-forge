use xex2::opt::ImageFlags;

use crate::pe;

// Sections and the file are aligned to the loader page size: 4 KB with
// SMALL_PAGES, else 64 KB.
pub const LARGE_PAGE: u32 = 0x1_0000;
pub const SMALL_PAGE: u32 = 0x1000;

/// The loader refuses other load addresses, with either page size.
pub const LOAD_ADDRESS_ALIGN: u32 = 0x1_0000;

/// Loader page size, which aligns the sections and the file.
pub fn page_size(image_flags: ImageFlags) -> u32 {
    if image_flags.contains(ImageFlags::SMALL_PAGES) { SMALL_PAGE } else { LARGE_PAGE }
}

/// Page size of an image loaded at `address`: 64 KB in 0x80000000-0x8FFFFFFF
/// and 4 KB (SMALL_PAGES) in 0x90000000-0x9FFFFFFF. `None` elsewhere: no
/// image loads there. A development kit refused a module with "XEX:
/// XexpLoadfile: Load address violation" (0xC000007B) when its page size
/// did not match (at 0x82000000 and 0x91D00000) and at 0x10000000,
/// 0x40000000 and 0xA0000000 with either page size.
pub fn image_page_size(address: u32) -> Option<u32> {
    match address >> 28 {
        0x8 => Some(LARGE_PAGE),
        0x9 => Some(SMALL_PAGE),
        _ => None,
    }
}

/// An RVA for `size` more bytes that get the access rights `characteristics`,
/// at a multiple of `align`: the first free one in the pages of sections with
/// the same rights, so that the image needs no page more than it must. Else a
/// page of their own at the end. `None` when the image would not be
/// addressable.
///
/// The loader protects whole pages, and takes a page as one kind: code,
/// writable data or read-only data.
pub fn free_rva(sections: &[pe::Section], size: u32, characteristics: u32, align: u32, page: u32) -> Option<u32> {
    let has_same_rights = |section: &pe::Section| has_rights(section, characteristics);
    let is_free = |start: u32| {
        let Some(end) = start.checked_add(size) else {
            return false;
        };
        sections.iter().all(|section| {
            let unit = if has_same_rights(section) { 1 } else { page };
            let section_end = section.rva + section.virtual_size;

            end <= section.rva / unit * unit || start >= section_end.next_multiple_of(unit)
        })
    };

    sections
        .iter()
        .filter(|section| has_same_rights(section))
        .map(|section| (section.rva + section.virtual_size).next_multiple_of(align))
        .filter(|start| is_free(*start))
        .min()
        .or_else(|| image_end(sections).checked_next_multiple_of(page))
        .filter(|start| start.checked_add(size).is_some())
}

/// As [`free_rva`], for bytes that are placed last and are not all zero. They
/// go behind zeros at the end of the image: the file leaves zeros out only
/// where other bytes follow them.
pub fn last_free_rva(
    sections: &[pe::Section],
    size: u32,
    characteristics: u32,
    align: u32,
    page: u32,
) -> Option<u32> {
    let last = sections.iter().max_by_key(|section| section.rva);
    if last.is_some_and(|section| section.data.is_empty() && has_rights(section, characteristics)) {
        return image_end(sections).checked_next_multiple_of(align).filter(|start| start.checked_add(size).is_some());
    }

    free_rva(sections, size, characteristics, align, page)
}

/// Whether `section` can share a page with bytes that get `characteristics`.
fn has_rights(section: &pe::Section, characteristics: u32) -> bool {
    const RIGHTS: u32 = pe::SCN_MEM_EXECUTE | pe::SCN_MEM_WRITE;

    (section.characteristics ^ characteristics) & RIGHTS == 0
}

pub fn image_end(sections: &[pe::Section]) -> u32 {
    sections.iter().map(|section| section.rva + section.virtual_size).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CODE: u32 = pe::SCN_CODE | pe::SCN_MEM_EXECUTE | pe::SCN_MEM_READ;
    const READ_ONLY: u32 = pe::SCN_INITIALIZED_DATA | pe::SCN_MEM_READ;
    const DATA: u32 = READ_ONLY | pe::SCN_MEM_WRITE;
    const ZEROS: u32 = pe::SCN_UNINITIALIZED_DATA | pe::SCN_MEM_READ | pe::SCN_MEM_WRITE;

    /// Code of `code` bytes, read-only data, data and zeros.
    fn sections(code: u32) -> Vec<pe::Section> {
        let read_only = 0x1000 + code.next_multiple_of(SMALL_PAGE);
        let data = read_only + SMALL_PAGE;

        [(0x1000, code, CODE), (read_only, 0x9d, READ_ONLY), (data, 0xb8, DATA), (data + 0xb8, 0x72, ZEROS)]
            .map(|(rva, virtual_size, characteristics)| pe::Section {
                name: [0; 8],
                rva,
                virtual_size,
                data: Vec::new(),
                characteristics,
            })
            .into()
    }

    #[test]
    fn a_part_shares_the_pages_of_its_rights() {
        let place = |size, rights, align| free_rva(&sections(0x8f1), size, rights, align, SMALL_PAGE);

        assert_eq!(place(0x48, CODE, 4), Some(0x18f4));
        assert_eq!(place(0x100, READ_ONLY, 0x80), Some(0x2100));
        // Behind the zeros, not over them.
        assert_eq!(place(0x90, DATA, 4), Some(0x312c));
        // The last pages can grow.
        assert_eq!(place(0x5000, DATA, 4), Some(0x312c));
    }

    #[test]
    fn the_last_part_goes_behind_zeros_at_the_end() {
        let mut sections = sections(0x8f1);
        let place = |sections: &[pe::Section], rights| last_free_rva(sections, 4, rights, 4, SMALL_PAGE);

        // Data in front of the zeros, with room between them.
        sections[2].data = vec![1; 0xb8];
        sections[3].rva += 0x100;
        assert_eq!(free_rva(&sections, 4, DATA, 4, SMALL_PAGE), Some(0x30b8));
        assert_eq!(place(&sections, DATA), Some(0x322c));

        // Something else is last, so the zeros stay out of the file anyway.
        sections.push(pe::Section {
            name: [0; 8],
            rva: 0x4000,
            virtual_size: 4,
            data: vec![1; 4],
            characteristics: READ_ONLY,
        });
        assert_eq!(place(&sections, DATA), Some(0x30b8));
    }

    #[test]
    fn a_part_without_room_gets_its_own_page() {
        let place = |code, size, rights| free_rva(&sections(code), size, rights, 4, SMALL_PAGE);

        assert_eq!(place(0xfb8, 0x48, CODE), Some(0x1fb8));
        assert_eq!(place(0xfb9, 0x48, CODE), Some(0x4000));
        assert_eq!(place(0x1000, 4, CODE), Some(0x4000));
        assert_eq!(place(0x8f1, 0x1000, READ_ONLY), Some(0x4000));
        assert_eq!(place(0x8f1, u32::MAX - 0x3000, READ_ONLY), None);
    }

    #[test]
    fn a_page_has_one_kind_of_section() {
        // A script of its own can leave code and data in one page.
        let mut sections = sections(0x8f1);
        sections[2].rva = 0x1a00;

        assert_eq!(free_rva(&sections, 4, CODE, 4, SMALL_PAGE), Some(0x4000));
    }
}
