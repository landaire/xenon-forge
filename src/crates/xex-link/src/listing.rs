//! `xex-link imports`: the imports of a XEX, one line per library, ordinal
//! and kind.

use std::collections::BTreeSet;

use rootcause::IntoReport;
use xex2::Xex2;
use xex2::writer::TargetMachine;

use crate::error::Result;
use crate::error::XexLinkError;
use crate::error::io;

/// The lines `<library> <ordinal> function|variable` of the imports of the
/// XEX at `path`, sorted. A function import has two records, the slot that
/// receives the export's address and then the thunk; a data import has the
/// slot only.
pub fn import_listing(path: &str) -> Result<BTreeSet<String>> {
    let data = io(path, std::fs::read(path))?;
    let unreadable = || XexLinkError::UnreadableXex { path: path.to_owned() };
    let xex = Xex2::parse(&data).map_err(|report| report.context(unreadable()))?;
    let Some(table) = xex.header.import_table() else {
        return Ok(BTreeSet::new());
    };
    let image = basefile(&xex, &data).ok_or_else(|| unreadable().into_report())?;
    let base = xex.security_info.image_info.load_address.0;
    let mut lines = BTreeSet::new();
    for library in &table.libraries {
        let records = library
            .records
            .iter()
            .map(|&va| {
                let record = va
                    .checked_sub(base)
                    .and_then(|offset| image.get(offset as usize..offset as usize + 4))
                    .ok_or_else(|| XexLinkError::ImportSlotOutsideImage { va }.into_report())?;
                Ok((va, u32::from_be_bytes([record[0], record[1], record[2], record[3]])))
            })
            .collect::<Result<Vec<_>>>()?;
        let mut index = 0;
        while let Some(&(va, record)) = records.get(index) {
            index += 1;
            let kind = match record >> 24 {
                0 if records.get(index).is_some_and(|&(_, next)| next == record | 1 << 24) => {
                    index += 1;
                    "function"
                }
                0 => "variable",
                1 => "function",
                _ => return Err(XexLinkError::BadVariable { va, record }.into_report()),
            };
            lines.insert(format!("{} {:#06x} {kind}", library.name, record & 0xffff));
        }
    }
    Ok(lines)
}

/// The PE image of `xex`. The signature is not checked, so a XEX of either
/// key or none lists; the master key that wraps the file key is the one,
/// devkit or retail, that gives a PE image.
fn basefile(xex: &Xex2, data: &[u8]) -> Option<Vec<u8>> {
    [TargetMachine::Devkit, TargetMachine::Retail]
        .into_iter()
        .filter_map(|machine| xex.extract_basefile_unchecked(data, machine).ok())
        .find(|image| is_pe(image))
}

/// Whether `image` starts with the MZ header whose `e_lfanew` points at a
/// PE signature.
fn is_pe(image: &[u8]) -> bool {
    let Some(&[0x4d, 0x5a]) = image.get(..2) else {
        return false;
    };
    let Some(&[a, b, c, d]) = image.get(0x3c..0x40) else {
        return false;
    };
    let pe = u32::from_le_bytes([a, b, c, d]) as usize;
    image.get(pe..pe.saturating_add(4)) == Some(b"PE\0\0")
}

/// Print the import listing of `path`; with `expect`, fail unless the
/// listing is exactly those lines.
pub fn imports(path: &str, expect: &[String]) -> Result<()> {
    let lines = import_listing(path)?;
    for line in &lines {
        println!("{line}");
    }
    if expect.is_empty() {
        return Ok(());
    }
    let expect = expect.iter().cloned().collect::<BTreeSet<_>>();
    if lines != expect {
        return Err(XexLinkError::ImportListing {
            missing: expect.difference(&lines).cloned().collect(),
            unexpected: lines.difference(&expect).cloned().collect(),
        }
        .into_report());
    }
    Ok(())
}
