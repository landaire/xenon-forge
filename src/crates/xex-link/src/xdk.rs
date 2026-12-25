//! Modules of the Xbox 360 SDK.
//!
//! The SDK links a PE file, and ImageXex turns the imports of that file into
//! the records that the console's loader reads. ImageXex gives a XEX only the
//! kinds and addresses of titles and their DLLs. So its image is moved here to
//! the load address of the manifest, by the relocations that the linker left
//! in the PE file, and wrapped again like any other module.

use rootcause::IntoReport;
use xenon_types::VirtualAddress;
use xex_relocations::RelocationError;
use xex_relocations::apply;
use xex_relocations::image_relocations;
use xex_relocations::import_libraries;
use xex_relocations::pe_relocations;
use xex2::Xex2;
use xex2::imports::ImportLibrary;
use xex2::opt::TlsInfo;

use crate::error::Report;
use crate::error::Result;
use crate::error::XexLinkError;
use crate::link::Module;
use crate::manifest::Manifest;

const INSTRUCTION_LEN: u32 = 4;

/// The module in `xex`, which ImageXex made from `pe`, at the load address of
/// `manifest`.
pub fn xdk_module(xex: &[u8], pe: &[u8], manifest: &Manifest, relocatable: bool) -> Result<Module> {
    let parsed = Xex2::parse(xex).map_err(unreadable)?;
    let mut image = parsed.extract_basefile(xex).map_err(unreadable)?;
    let image_info = &parsed.security_info.image_info;
    let from = image_info.load_address.0;
    let to = manifest.load_address.0;
    if (from | to) & 0xFFFF != 0 {
        return Err(relocation(RelocationError::UnalignedMove { from, to }));
    }

    let linked = pe_relocations(&parsed, &image, pe).map_err(relocation)?;
    let relocations = image_relocations(&parsed, &image, linked.clone()).map_err(relocation)?;
    let delta = to.wrapping_sub(from);
    apply(&mut image, &relocations, (delta >> 16) as u16).map_err(relocation)?;

    // Moves the address of `len` bytes. Zero is no address.
    let moved = |what, address: u32, len: u32| {
        if address == 0 {
            return Ok(None);
        }
        let end = address.checked_sub(from).and_then(|offset| offset.checked_add(len));
        if end.is_none_or(|end| end as usize > image.len()) {
            return Err(XexLinkError::XdkAddress { what, address }.into_report());
        }
        Ok(Some(VirtualAddress(address.wrapping_add(delta))))
    };
    let entry = parsed.header.entry_point().unwrap_or(0);
    let entry =
        moved("entry point", entry, INSTRUCTION_LEN)?.ok_or_else(|| XexLinkError::NoEntryPoint.into_report())?;
    // `pe_relocations` found every record in the image.
    let imports = import_libraries(&parsed)
        .map_err(relocation)?
        .into_iter()
        .map(|library| ImportLibrary {
            records: library.records.iter().map(|record| record.wrapping_add(delta)).collect(),
            ..library
        })
        .collect();
    let tls_data = parsed.header.tls_info().unwrap_or(TlsInfo {
        slot_count: 0,
        raw_data_address: 0,
        data_size: 0,
        raw_data_size: 0,
    });

    let export_table = moved("export table", image_info.export_table_address, 0)?;
    let raw_data = moved("thread-local data", tls_data.raw_data_address, tls_data.raw_data_size)?;

    Ok(Module {
        image,
        entry,
        imports,
        export_table,
        resources: Vec::new(),
        tls_data: TlsInfo { raw_data_address: raw_data.map_or(0, |address| address.0), ..tls_data },
        relocations: relocatable.then_some(linked),
    })
}

fn unreadable(report: xex2::error::Report) -> Report {
    XexLinkError::Xex(format!("{report:?}")).into_report()
}

fn relocation(error: RelocationError) -> Report {
    XexLinkError::Relocation(error).into_report()
}
