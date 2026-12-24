use object::Object;
use rootcause::IntoReport;
use xenon_types::VirtualAddress;
use xex_relocations::Relocation;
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
use crate::layout::image_end;
use crate::layout::page_size;
use crate::manifest::Manifest;
use crate::pdata::exception_directory;
use crate::pe;
use crate::relocations::elf_relocations;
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
    /// The initial data of the thread-local variables. The manifest sets the
    /// slot count.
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

/// Lay out the ELF `data` as a PE image, with the data that the loader reads
/// after it.
fn elf_module(data: &[u8], manifest: &Manifest, resources: &[ResourceFile], relocatable: bool) -> Result<Module> {
    // Loader-read data appended after the ELF image: the IAT, then the export
    // table in a code section, then the resources.
    const LOADER_SECTION: [u8; 8] = *b".xload\0\0";
    const EXPORT_TABLE_SECTION: [u8; 8] = *b".xexp\0\0\0";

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
    let loader_rva = image_end(&sections).div_ceil(page) * page;
    let DirectImports { libraries: imports, iat: loader_data } = prepare_direct_imports(
        &thunks,
        &variables,
        &mut sections,
        base,
        base + loader_rva,
        manifest.imports.version,
        manifest.imports.min_version,
    )?;
    let export_table = manifest_export_table(manifest, &exports, &sections, base)?;

    let next_rva = if loader_data.is_empty() {
        loader_rva
    } else {
        let next_rva = (loader_rva + loader_data.len() as u32).div_ceil(page) * page;
        sections.push(pe::Section {
            name: LOADER_SECTION,
            rva: loader_rva,
            virtual_size: loader_data.len() as u32,
            data: loader_data,
            characteristics: pe::SCN_INITIALIZED_DATA | pe::SCN_MEM_READ | pe::SCN_MEM_WRITE,
        });
        next_rva
    };

    // The hypervisor resolves imports only against an export table in pages it
    // loads into protected memory, which are the code pages; stock xbdm.xex
    // keeps its table in .text.
    let export_table = export_table.map(|table| {
        sections.push(pe::Section {
            name: EXPORT_TABLE_SECTION,
            rva: next_rva,
            virtual_size: table.len() as u32,
            data: table,
            characteristics: pe::SCN_CODE | pe::SCN_MEM_EXECUTE | pe::SCN_MEM_READ,
        });
        VirtualAddress(base + next_rva)
    });

    // Resources start on their own page, so their pages are read-only data.
    let resource_entries = if resources.is_empty() {
        Vec::new()
    } else {
        let rva = image_end(&sections).div_ceil(page) * page;
        let placed = place_resources(resources, base, rva)?;
        sections.push(placed.section);
        placed.entries
    };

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
    if let Some(slot_count) = manifest.tls_slots {
        builder = builder.tls_info(TlsInfo { slot_count, ..module.tls_data });
    }
    let xex = builder.build().map_err(|e| XexLinkError::Xex(format!("{e:?}")).into_report())?;

    match module.relocations {
        Some(relocations) => attach(&xex, relocations).map_err(|error| XexLinkError::Relocation(error).into_report()),
        None => Ok(xex),
    }
}
