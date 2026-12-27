use object::Object;
use rootcause::IntoReport;
use xenon_types::VirtualAddress;
use xex_relocations::Relocation;
use xex_relocations::align_imports;
use xex_relocations::attach;
use xex2::builder::EncryptionTarget;
use xex2::builder::Xex2Builder;
use xex2::imports::ImportLibrary;
use xex2::opt::ModuleFlags;
use xex2::opt::ResourceEntry;
use xex2::opt::TlsInfo;

use crate::args::Config;
use crate::args::Input;
use crate::elf::collect_sections;
use crate::error::Result;
use crate::error::XexLinkError;
use crate::error::io;
use crate::exports::collect_exports;
use crate::exports::manifest_export_table;
use crate::imports::DirectImports;
use crate::imports::collect_import_libraries;
use crate::imports::collect_thunks;
use crate::imports::collect_variable_libraries;
use crate::imports::collect_variables;
use crate::imports::prepare_direct_imports;
use crate::layout::free_rva;
use crate::layout::last_free_rva;
use crate::layout::page_size;
use crate::manifest::Manifest;
use crate::pdata::exception_directory;
use crate::pe;
use crate::relocations::elf_relocations;
use crate::resources::RESOURCE_ACCESS;
use crate::resources::ResourceFile;
use crate::resources::place_resources;
use crate::xdk::xdk_module;

/// A linked module at the load address of its manifest.
pub struct Module {
    /// The PE image as the loader maps it.
    pub image: Vec<u8>,
    pub entry: VirtualAddress,
    pub imports: Vec<ImportLibrary>,
    pub export_table: Option<VirtualAddress>,
    pub resources: Vec<ResourceEntry>,
    /// The initial data of the thread-local variables, and the slot count of a
    /// module that has some, unless the manifest sets one.
    pub tls_data: TlsInfo,
    /// The linker's relocations of a relocatable module.
    pub relocations: Option<Vec<Relocation>>,
}

/// Link the module at `config.input` into a XEX at `config.output` and print a
/// summary line.
pub fn link(config: Config) -> Result<()> {
    let Config { input, output, manifest, resources, relocatable } = config;
    let base = manifest.load_address.0;

    let module = match input {
        Input::Elf(path) => {
            let data = io(&path, std::fs::read(&path))?;
            elf_module(&data, &manifest, &resources, relocatable)?
        }
        Input::Xdk { .. } if !resources.is_empty() => return Err(XexLinkError::XdkResources.into_report()),
        Input::Xdk { .. } if manifest.exports.is_some() => return Err(XexLinkError::XdkExports.into_report()),
        Input::Xdk { pe, xex } => {
            let pe = io(&pe, std::fs::read(&pe))?;
            let xex = io(&xex, std::fs::read(&xex))?;
            xdk_module(&xex, &pe, &manifest, relocatable)?
        }
    };
    let Module { entry, .. } = module;
    let library_count = module.imports.len();
    let resource_count = module.resources.len();

    let xex = package(module, &manifest)?;
    io(&output, std::fs::write(&output, &xex))?;

    let relocatable = if relocatable { ", relocatable" } else { "" };
    let compressed = if manifest.compress { ", compressed" } else { "" };
    let encrypted = match manifest.encryption_target {
        Some(EncryptionTarget::Devkit) => ", encrypted with devkit key",
        Some(EncryptionTarget::Retail) => ", encrypted with retail key",
        None => "",
    };
    println!(
        "wrote {output} ({} bytes), entry {:#010x}, base {base:#010x}, imports from {library_count} module(s), {resource_count} resource(s){relocatable}{compressed}{encrypted}",
        xex.len(),
        entry.0,
    );

    Ok(())
}

/// Lay out the ELF `data` as a PE image, with the data that the loader reads.
fn elf_module(data: &[u8], manifest: &Manifest, resources: &[ResourceFile], relocatable: bool) -> Result<Module> {
    // Loader-read data that the linker does not know: the IAT, the export
    // table in a code section, and the resources. Each goes into pages of its
    // access rights.
    const LOADER_SECTION: [u8; 8] = *b".xload\0\0";
    const EXPORT_TABLE_SECTION: [u8; 8] = *b".xexp\0\0\0";
    const IAT_ACCESS: u32 = pe::SCN_INITIALIZED_DATA | pe::SCN_MEM_READ | pe::SCN_MEM_WRITE;
    // The hypervisor resolves imports only against an export table in pages it
    // loads into protected memory, which are the code pages; stock xbdm.xex
    // keeps its table in .text.
    const EXPORT_TABLE_ACCESS: u32 = pe::SCN_CODE | pe::SCN_MEM_EXECUTE | pe::SCN_MEM_READ;
    const WORD: u32 = 4;

    let base = manifest.load_address.0;
    let page = page_size(manifest.image_flags);
    let elf = object::File::parse(data).map_err(|e| XexLinkError::Elf(e).into_report())?;

    let entry = elf.entry() as u32;
    if entry < base {
        return Err(XexLinkError::EntryBelowBase { entry, base }.into_report());
    }

    let mut sections = collect_sections(&elf, base)?;
    let exception_directory = exception_directory(&mut sections)?;

    let relocations = relocatable
        .then(|| elf_relocations(&elf, &sections, base))
        .transpose()
        .map_err(|error| XexLinkError::ElfRelocation(error).into_report())?;

    let custom_libraries = collect_import_libraries(&elf)?;
    let variable_libraries = collect_variable_libraries(&elf)?;
    let thunks = collect_thunks(&elf, &custom_libraries)?;
    let variables = collect_variables(&elf, &custom_libraries, &variable_libraries)?;
    let exports = collect_exports(&elf)?;
    let too_large = || XexLinkError::ImageTooLarge.into_report();
    let export_table = match manifest_export_table(manifest, &exports, &sections, base)? {
        Some(table) => {
            let size = table.len() as u32;
            let rva = free_rva(&sections, size, EXPORT_TABLE_ACCESS, WORD, page).ok_or_else(too_large)?;
            sections.push(pe::Section {
                name: EXPORT_TABLE_SECTION,
                rva,
                virtual_size: size,
                data: table,
                characteristics: EXPORT_TABLE_ACCESS,
            });
            Some(VirtualAddress(base + rva))
        }
        None => None,
    };

    let resource_entries = if resources.is_empty() {
        Vec::new()
    } else {
        let placed =
            place_resources(resources, base, |size, align| free_rva(&sections, size, RESOURCE_ACCESS, align, page))?;
        sections.push(placed.section);
        placed.entries
    };

    // Each thunk has one word in the IAT.
    let iat_size = thunks.len() as u32 * WORD;
    let loader_rva = last_free_rva(&sections, iat_size, IAT_ACCESS, WORD, page).ok_or_else(too_large)?;
    let DirectImports { libraries: imports, iat: loader_data } = prepare_direct_imports(
        &thunks,
        &variables,
        &mut sections,
        base,
        base + loader_rva,
        manifest.imports.version,
        manifest.imports.min_version,
    )?;
    if !loader_data.is_empty() {
        debug_assert_eq!(loader_data.len() as u32, iat_size);
        sections.push(pe::Section {
            name: LOADER_SECTION,
            rva: loader_rva,
            virtual_size: iat_size,
            data: loader_data,
            characteristics: IAT_ACCESS,
        });
    }
    // The section table of a PE file is in the order of the addresses.
    sections.sort_by_key(|section| section.rva);

    let image = pe::PeImage {
        image_base: base,
        entry_rva: entry - base,
        section_alignment: page,
        file_alignment: page,
        sections,
        exception_directory,
        dll: manifest.module_flags.contains(ModuleFlags::DLL),
    };

    Ok(Module {
        image: image.build()?,
        entry: VirtualAddress(entry),
        imports,
        export_table,
        resources: resource_entries,
        tls_data: TlsInfo { slot_count: 0, raw_data_address: 0, data_size: 0, raw_data_size: 0 },
        relocations,
    })
}

/// Wrap `module` as a XEX with the metadata of `manifest`.
fn package(module: Module, manifest: &Manifest) -> Result<Vec<u8>> {
    let mut builder = Xex2Builder::new(module.image)
        .load_address(manifest.load_address)
        .entry_point(module.entry)
        .title_id(manifest.title_id)
        .media_id(manifest.media_id)
        .version(manifest.version)
        .base_version(manifest.base_version)
        .image_flags(manifest.image_flags)
        .module_flags(manifest.module_flags)
        .imports(module.imports)
        .resources(module.resources);
    if let Some(table) = module.export_table {
        builder = builder.export_table(table);
    }
    if let Some(target) = manifest.encryption_target {
        builder = builder.encrypt(target);
    }
    if let Some(path) = &manifest.bounding_path {
        builder = builder.bounding_path(path.clone());
    }
    if manifest.compress {
        builder = builder.compress();
    }
    let own_slots = (module.tls_data.data_size != 0).then_some(module.tls_data.slot_count);
    if let Some(slot_count) = manifest.tls_slots.or(own_slots) {
        builder = builder.tls_info(TlsInfo { slot_count, ..module.tls_data });
    }
    let xex = builder.build().map_err(|e| XexLinkError::Xex(format!("{e:?}")).into_report())?;

    match module.relocations {
        Some(relocations) => attach(&xex, relocations),
        // The builder places the import libraries without regard to the page
        // that the hypervisor hashes each from.
        None => align_imports(&xex).map(|aligned| aligned.unwrap_or(xex)),
    }
    .map_err(|error| XexLinkError::Relocation(error).into_report())
}

#[cfg(test)]
mod tests {
    use xenon_types::Version;
    use xex_relocations::RelocationError;
    use xex_relocations::import_libraries;
    use xex2::Xex2;

    use super::*;
    use crate::kind::ModuleKind;

    const BASE: u32 = 0x8800_0000;

    fn module(records: &[u32], tls_data: TlsInfo) -> Module {
        let image = pe::PeImage {
            image_base: BASE,
            entry_rva: 0x1_0000,
            section_alignment: 0x1_0000,
            file_alignment: 0x1_0000,
            sections: vec![pe::Section {
                name: *b".text\0\0\0",
                rva: 0x1_0000,
                virtual_size: 0x1_0000,
                data: vec![0; 0x1_0000],
                characteristics: pe::SCN_CODE | pe::SCN_MEM_EXECUTE | pe::SCN_MEM_READ,
            }],
            exception_directory: None,
            dll: true,
        };
        let imports = ["xboxkrnl.exe", "xam.xex"].into_iter().zip(records).map(|(name, count)| ImportLibrary {
            name: name.to_owned(),
            digest: Default::default(),
            import_id: 1,
            version: Version::from(0u32),
            version_min: Version::from(0u32),
            records: (0..*count).map(|index| BASE + 0x1_0000 + index * 4).collect(),
        });

        Module {
            image: image.build().unwrap(),
            entry: VirtualAddress(BASE + 0x1_0000),
            imports: imports.collect(),
            export_table: None,
            resources: Vec::new(),
            tls_data,
            relocations: None,
        }
    }

    const NO_TLS: TlsInfo = TlsInfo { slot_count: 0, raw_data_address: 0, data_size: 0, raw_data_size: 0 };
    const TLS: TlsInfo =
        TlsInfo { slot_count: 64, raw_data_address: BASE + 0x1_0000, data_size: 0x10, raw_data_size: 0x10 };

    /// A module as ImageXex makes it, after `change`, and the PE file of the
    /// linker, which has a block of base relocations without entries.
    fn sdk_module(change: impl FnOnce(&mut Module)) -> (Vec<u8>, Vec<u8>) {
        try_sdk_module(change).unwrap()
    }

    /// [`sdk_module`], which fails when the builder refuses `change`.
    fn try_sdk_module(change: impl FnOnce(&mut Module)) -> Result<(Vec<u8>, Vec<u8>)> {
        const BLOCK: u32 = 0x1_8000;
        const BLOCK_LEN: u32 = 8;
        const DIRECTORY: usize = 24 + 96 + 5 * 8;

        let mut module = module(&[2], TLS);
        let pe = &mut module.image;
        let header = u32::from_le_bytes(pe[0x3C..0x40].try_into().unwrap()) as usize;
        pe[header + DIRECTORY..][..4].copy_from_slice(&BLOCK.to_le_bytes());
        pe[header + DIRECTORY + 4..][..4].copy_from_slice(&BLOCK_LEN.to_le_bytes());
        pe[BLOCK as usize + 4..][..4].copy_from_slice(&BLOCK_LEN.to_le_bytes());
        let pe = pe.clone();
        change(&mut module);

        Ok((package(module, &Manifest::new(ModuleKind::TitleDll, false))?, pe))
    }

    #[test]
    fn an_sdk_module_moves_to_the_address_of_the_manifest() {
        const TO: u32 = 0x8900_0000;
        let (xex, pe) = sdk_module(|_| {});
        let manifest = Manifest { load_address: VirtualAddress(TO), ..Manifest::new(ModuleKind::TitleDll, false) };

        let module = xdk_module(&xex, &pe, &manifest, false).unwrap();

        assert_eq!(module.entry.0, TO + 0x1_0000);
        assert_eq!(module.imports[0].records, [TO + 0x1_0000, TO + 0x1_0004]);
        assert_eq!(module.tls_data.raw_data_address, TO + 0x1_0000);
    }

    #[test]
    fn addresses_outside_an_sdk_module_are_refused() {
        let changes: [(fn(&mut Module, u32), &str); 3] = [
            (|module, address| module.entry.0 = address, "entry point"),
            (|module, address| module.tls_data.raw_data_address = address, "thread-local data"),
            (|module, address| module.imports[0].records[1] = address, "MalformedImports"),
        ];

        for (change, message) in changes {
            for address in [BASE - 4, BASE + 0x1_FFFE, 0xFFFF_FFFE] {
                let (xex, pe) = sdk_module(|module| change(module, address));

                let result = xdk_module(&xex, &pe, &Manifest::new(ModuleKind::TitleDll, false), false);
                let report = format!("{:?}", result.err().unwrap());
                assert!(report.contains(message), "{address:#x}: {report}");
            }
        }
    }

    #[test]
    fn a_mutated_sdk_module_is_refused_or_gives_a_valid_one() {
        const PE_CASES: usize = 300;
        // Each signs the module that it changes.
        const XEX_CASES: usize = 40;

        let (xex, pe) = sdk_module(|_| {});
        let manifest =
            Manifest { load_address: VirtualAddress(0x8900_0000), ..Manifest::new(ModuleKind::TitleDll, false) };
        // xorshift64: the same changes in every run.
        let mut state = 0x5844_4B21u64;
        let mut below = |limit: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % limit as u64) as usize
        };
        let mut mutate = |old: u32| match below(3) {
            0 => [0, 1, 7, 9, 0x7FFF_FFFF, 0xFFFF_FFFF][below(6)],
            1 => old.wrapping_add([1, 2, 4, 0x1_0000][below(4)]),
            _ => old.wrapping_sub([1, 2, 4, 0x1_0000][below(4)]),
        };
        // The image is read before anything is refused: every XEX is signed.
        let check = |xex: &[u8], pe: &[u8], has_changed: bool, sign: bool, counts: &mut [usize; 2]| {
            let result = xdk_module(xex, pe, &manifest, true);
            counts[usize::from(result.is_ok())] += usize::from(has_changed);
            if let Ok(module) = result
                && sign
                && let Ok(xex) = package(module, &manifest)
            {
                xex_relocations::parse(&xex).unwrap().extract_basefile(&xex).unwrap();
                assert!(align_imports(&xex).unwrap().is_none());
            }
        };

        let mut pe_counts = [0; 2];
        for index in 0..PE_CASES {
            let mut pe = pe.clone();
            let field = &mut pe[0x3C + index % 0x90 * 2..][..4];
            let old = u32::from_le_bytes(field.try_into().unwrap());
            let value = mutate(old);
            field.copy_from_slice(&value.to_le_bytes());
            check(&xex, &pe, value != old, index % 32 == 0, &mut pe_counts);
        }

        let mut xex_counts = [0; 2];
        for index in 0..XEX_CASES {
            let mut has_changed = false;
            let mutated = try_sdk_module(|module| {
                let field = match index % 7 {
                    0 => &mut module.entry.0,
                    1 => &mut module.tls_data.raw_data_address,
                    2 => &mut module.tls_data.raw_data_size,
                    3 => &mut module.tls_data.data_size,
                    4 => &mut module.export_table.insert(VirtualAddress(BASE + 0x1_0000)).0,
                    record => &mut module.imports[0].records[record - 5],
                };
                let value = mutate(*field);
                has_changed = value != *field;
                *field = value;
            });
            // The builder takes an export table only in the image.
            let Ok((xex, pe)) = mutated else { continue };
            check(&xex, &pe, has_changed, true, &mut xex_counts);
        }

        for counts in [pe_counts, xex_counts] {
            assert!(counts.iter().all(|count| *count > 0), "{pe_counts:?} {xex_counts:?}");
        }
    }

    #[test]
    fn a_malformed_import_table_is_no_empty_one() {
        const IMPORTS: [u8; 4] = [0x00, 0x01, 0x03, 0xFF];
        let (mut xex, _) = sdk_module(|_| {});
        let entry = (0x18..).step_by(8).find(|at| xex[*at..][..4] == IMPORTS).unwrap();
        let table = u32::from_be_bytes(xex[entry + 4..][..4].try_into().unwrap()) as usize;
        // The size of the names.
        xex[table + 4..][..4].copy_from_slice(&0xFFFF_FFF0u32.to_be_bytes());

        assert!(matches!(import_libraries(&Xex2::parse(&xex).unwrap()), Err(RelocationError::MalformedImports)));
    }

    #[test]
    fn import_libraries_do_not_cross_a_header_page() {
        // The first library ends in the first page, where the second one would
        // start and cross into the next.
        let xex = package(module(&[600, 600], NO_TLS), &Manifest::new(ModuleKind::TitleDll, false)).unwrap();

        assert!(align_imports(&xex).unwrap().is_none());
        let records = import_libraries(&Xex2::parse(&xex).unwrap()).unwrap();
        assert_eq!(records.iter().map(|library| library.records.len()).collect::<Vec<_>>(), [600, 600]);
    }

    #[test]
    fn a_dll_keeps_its_thread_local_data() {
        let manifest = Manifest::new(ModuleKind::TitleDll, false);

        let with_data = package(module(&[1], TLS), &manifest).unwrap();
        let tls = Xex2::parse(&with_data).unwrap().header.tls_info().unwrap();
        assert_eq!((tls.slot_count, tls.raw_data_address, tls.data_size), (64, BASE + 0x1_0000, 0x10));

        let without = package(module(&[1], NO_TLS), &manifest).unwrap();
        assert!(Xex2::parse(&without).unwrap().header.tls_info().is_none());
    }
}
