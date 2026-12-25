//! XEX metadata read from a TOML manifest.

mod error;

use std::path::Path;

use bitflags::Flags;
use serde::Deserialize;
use toml::Spanned;
use xenon_types::MediaId;
use xenon_types::TitleId;
use xenon_types::Version;
use xenon_types::VirtualAddress;
use xex2::builder::BoundingPath;
use xex2::builder::EncryptionTarget;
use xex2::opt::ImageFlags;
use xex2::opt::ModuleFlags;

use crate::imports::ExportingModule;
use crate::imports::LIBRARIES;
use crate::kind::ModuleKind;
use crate::layout::LARGE_PAGE;
use crate::layout::LOAD_ADDRESS_ALIGN;
use crate::layout::SMALL_PAGE;
use crate::layout::image_page_size;
use crate::manifest::error::Location;
use crate::manifest::error::ManifestErrorKind;
use crate::manifest::error::ManifestKey;
use crate::manifest::error::VersionError;

pub use self::error::ManifestError;
pub use self::error::ManifestWarning;

pub const DEFAULT_IMPORT_VERSION: Version = Version { major: 2, minor: 0, build: 21173, revision: 0 };
pub const DEFAULT_IMPORT_MIN_VERSION: Version = Version { major: 2, minor: 0, build: 1861, revision: 0 };
/// TLS slots of a title without `tls_slots`, the XDK default. Without a
/// TLS_INFO header the kernel gives a title no slots, and std aborts.
pub const DEFAULT_TITLE_TLS_SLOTS: u32 = 64;

/// XEX metadata.
#[derive(Debug, PartialEq)]
pub struct Manifest {
    pub title_id: TitleId,
    pub media_id: MediaId,
    pub load_address: VirtualAddress,
    /// Title version, also recorded in the export table.
    pub version: Version,
    pub base_version: Version,
    pub image_flags: ImageFlags,
    pub module_flags: ModuleFlags,
    pub bounding_path: Option<BoundingPath>,
    pub compress: bool,
    pub encryption_target: Option<EncryptionTarget>,
    pub imports: ImportVersions,
    pub exports: Option<ExportSettings>,
    /// Thread-local storage slots recorded in the TLS_INFO header, if any.
    pub tls_slots: Option<u32>,
}

/// Versions recorded in every import library descriptor.
#[derive(Debug, PartialEq)]
pub struct ImportVersions {
    pub version: Version,
    pub min_version: Version,
}

/// Identity of the emitted export table.
#[derive(Debug, PartialEq)]
pub struct ExportSettings {
    pub library: ExportLibrary,
    pub min_version: Version,
}

/// Module id recorded in the export table. The loader checks it only when
/// another XEX imports this module: the id must equal the importer's import
/// library id. `XexGetProcedureAddress` never reads it.
#[derive(Debug, PartialEq)]
pub enum ExportLibrary {
    /// A system module with its fixed import id.
    System(&'static ExportingModule),
    /// Another module, such as a third-party DLL, with the given id.
    Custom { library_id: u32 },
    /// No id, written as 0. The exports resolve only through
    /// `XexGetProcedureAddress`.
    Unidentified,
}

impl ExportLibrary {
    /// The id written to the export table.
    pub fn table_id(&self) -> u32 {
        match self {
            Self::System(module) => module.import_id,
            Self::Custom { library_id } => *library_id,
            Self::Unidentified => 0,
        }
    }
}

impl Manifest {
    /// The metadata of a module of `kind` without a manifest.
    pub fn new(kind: ModuleKind, relocatable: bool) -> Self {
        let load_address = kind.load_address(relocatable);
        Self {
            title_id: TitleId(0),
            media_id: MediaId(0),
            load_address,
            version: Version::from(0u32),
            base_version: Version::from(0u32),
            image_flags: match image_page_size(load_address.0) {
                Some(SMALL_PAGE) => ImageFlags::SMALL_PAGES,
                _ => ImageFlags::empty(),
            },
            module_flags: kind.module_flags(),
            bounding_path: None,
            compress: false,
            encryption_target: None,
            imports: ImportVersions { version: DEFAULT_IMPORT_VERSION, min_version: DEFAULT_IMPORT_MIN_VERSION },
            exports: None,
            // A DLL uses the slots of its title.
            tls_slots: (kind == ModuleKind::Title).then_some(DEFAULT_TITLE_TLS_SLOTS),
        }
    }

    /// Parse and validate the manifest `text` of a module of `kind`; `path` is
    /// recorded in errors. Settings the loader is known to refuse are kept and
    /// reported as warnings.
    pub fn parse(
        path: &Path,
        text: &str,
        kind: ModuleKind,
        relocatable: bool,
    ) -> Result<(Self, Vec<ManifestWarning>), ManifestError> {
        let fail = |kind| ManifestError { path: path.to_path_buf(), kind };

        let raw: RawManifest = toml::from_str(text).map_err(|error| {
            fail(ManifestErrorKind::Parse {
                location: error.span().map(|span| Location::at(text, span.start)),
                message: error.message().to_string(),
            })
        })?;

        raw.resolve(text, kind, relocatable).map_err(fail)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    title_id: Option<TitleId>,
    media_id: Option<MediaId>,
    load_address: Option<Spanned<VirtualAddress>>,
    version: Option<Spanned<String>>,
    base_version: Option<Spanned<String>>,
    image_flags: Option<Vec<Spanned<String>>>,
    page_size: Option<Spanned<u32>>,
    module_flags: Option<Vec<Spanned<String>>>,
    bounding_path: Option<Spanned<String>>,
    compress: Option<bool>,
    encrypt: Option<RawEncryptionTarget>,
    imports: Option<RawImports>,
    exports: Option<RawExports>,
    tls_slots: Option<u32>,
}

impl RawManifest {
    // Absent keys take the values used without a manifest.
    fn resolve(
        self,
        text: &str,
        kind: ModuleKind,
        relocatable: bool,
    ) -> Result<(Manifest, Vec<ManifestWarning>), ManifestErrorKind> {
        let defaults = Manifest::new(kind, relocatable);
        let mut warnings = Vec::new();

        let image_flags_location =
            self.image_flags.as_ref().and_then(|names| names.first()).map(|name| Location::at(text, name.span().start));
        let mut image_flags: ImageFlags = match self.image_flags {
            Some(names) => flags(text, ManifestKey::ImageFlags, names)?,
            // Follows the page size, which the load address decides.
            None => ImageFlags::empty(),
        };
        let module_flags = match self.module_flags {
            Some(names) => module_flags(text, names, kind)?,
            None => defaults.module_flags,
        };

        let (load_address, location) = match self.load_address {
            Some(address) => (address.get_ref().0, Some(Location::at(text, address.span().start))),
            None => (defaults.load_address.0, None),
        };

        // A page size set with `page_size` or SMALL_PAGES is kept. Otherwise
        // the load address decides it where the loader requires one.
        let requested = match self.page_size {
            Some(page_size) => {
                let page = *page_size.get_ref();
                let page_location = Location::at(text, page_size.span().start);
                if page != SMALL_PAGE && page != LARGE_PAGE {
                    return Err(ManifestErrorKind::InvalidPageSize { page_size: page, location: page_location });
                }
                if page == LARGE_PAGE && image_flags.contains(ImageFlags::SMALL_PAGES) {
                    return Err(ManifestErrorKind::ConflictingPageSize { location: page_location });
                }
                Some((page, Some(page_location)))
            }
            None if image_flags.contains(ImageFlags::SMALL_PAGES) => Some((SMALL_PAGE, image_flags_location)),
            None => None,
        };
        let required = image_page_size(load_address);
        if relocatable && required != Some(SMALL_PAGE) {
            return Err(ManifestErrorKind::ImmovableLoadAddress {
                address: load_address,
                default: defaults.load_address.0,
                location,
            });
        }
        if required.is_none() {
            warnings.push(ManifestWarning::LoadAddressOutsideImages { address: load_address, location });
        }
        let page = match (requested, required) {
            (Some((page, page_location)), Some(required)) if page != required => {
                warnings.push(ManifestWarning::PageSizeMismatch {
                    address: load_address,
                    page_size: page,
                    required,
                    location: page_location,
                });
                page
            }
            (Some((page, _)), _) => page,
            (None, Some(required)) => required,
            (None, None) => LARGE_PAGE,
        };
        image_flags.set(ImageFlags::SMALL_PAGES, page == SMALL_PAGE);
        if load_address % LOAD_ADDRESS_ALIGN != 0 {
            return Err(ManifestErrorKind::UnalignedLoadAddress { address: load_address, location });
        }
        let load_address = VirtualAddress(load_address);

        let bounding_path = self
            .bounding_path
            .map(|value| {
                BoundingPath::new(value.get_ref().as_str()).map_err(|_| ManifestErrorKind::InvalidBoundingPath {
                    location: Location::at(text, value.span().start),
                    value: value.into_inner(),
                })
            })
            .transpose()?;

        let imports = match self.imports {
            Some(imports) => ImportVersions {
                version: version(text, ManifestKey::ImportsVersion, imports.version, defaults.imports.version)?,
                min_version: version(
                    text,
                    ManifestKey::ImportsMinVersion,
                    imports.min_version,
                    defaults.imports.min_version,
                )?,
            },
            None => defaults.imports,
        };
        let exports = self.exports.map(|exports| exports.resolve(text)).transpose()?;

        let manifest = Manifest {
            title_id: self.title_id.unwrap_or(defaults.title_id),
            media_id: self.media_id.unwrap_or(defaults.media_id),
            load_address,
            version: version(text, ManifestKey::Version, self.version, defaults.version)?,
            base_version: version(text, ManifestKey::BaseVersion, self.base_version, defaults.base_version)?,
            image_flags,
            module_flags,
            bounding_path,
            compress: self.compress.unwrap_or(defaults.compress),
            encryption_target: self.encrypt.map(|target| match target {
                RawEncryptionTarget::Devkit => EncryptionTarget::Devkit,
                RawEncryptionTarget::Retail => EncryptionTarget::Retail,
            }),
            imports,
            exports,
            // Zero: no header, which gives the same zero slots.
            tls_slots: match self.tls_slots {
                Some(0) => None,
                Some(slots) => Some(slots),
                None => defaults.tls_slots,
            },
        };
        Ok((manifest, warnings))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawEncryptionTarget {
    Devkit,
    Retail,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawImports {
    version: Option<Spanned<String>>,
    min_version: Option<Spanned<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawExports {
    module: Option<Spanned<String>>,
    library_id: Option<Spanned<u32>>,
    min_version: Option<Spanned<String>>,
}

impl RawExports {
    fn resolve(self, text: &str) -> Result<ExportSettings, ManifestErrorKind> {
        let library = match (self.module, self.library_id) {
            (Some(_), Some(library_id)) => {
                return Err(ManifestErrorKind::ConflictingExportLibrary {
                    location: Location::at(text, library_id.span().start),
                });
            }
            (Some(name), None) => {
                ExportLibrary::System(LIBRARIES.iter().find(|module| module.name == name.get_ref()).ok_or_else(
                    || ManifestErrorKind::UnknownExportModule {
                        location: Location::at(text, name.span().start),
                        name: name.get_ref().clone(),
                    },
                )?)
            }
            (None, Some(library_id)) => ExportLibrary::Custom { library_id: library_id.into_inner() },
            (None, None) => ExportLibrary::Unidentified,
        };
        let min_version = version(text, ManifestKey::ExportsMinVersion, self.min_version, DEFAULT_IMPORT_MIN_VERSION)?;

        Ok(ExportSettings { library, min_version })
    }
}

fn version(
    text: &str,
    key: ManifestKey,
    value: Option<Spanned<String>>,
    default: Version,
) -> Result<Version, ManifestErrorKind> {
    let Some(value) = value else {
        return Ok(default);
    };

    parse_version(value.get_ref()).map_err(|reason| ManifestErrorKind::InvalidVersion {
        key,
        location: Location::at(text, value.span().start),
        value: value.into_inner(),
        reason,
    })
}

/// Parse a version as dotted `major.minor.build.revision`, or a packed `0xHEX`.
fn parse_version(value: &str) -> Result<Version, VersionError> {
    if !value.contains('.') {
        let digits = value.strip_prefix("0x").or_else(|| value.strip_prefix("0X")).unwrap_or(value);
        return u32::from_str_radix(digits, 16).map(Version::from).map_err(VersionError::Packed);
    }

    let mut parts = [0u16; 4];
    for (index, field) in value.split('.').enumerate() {
        let part = parts.get_mut(index).ok_or(VersionError::TooManyFields)?;
        *part = field.parse::<u16>().map_err(|error| VersionError::Field { index, error })?;
    }

    // Version packs as major:4, minor:4, build:16, revision:8. Reject fields
    // that would overflow their width and silently corrupt neighbors.
    let [major, minor, build, revision] = parts;
    if major > 0xF {
        return Err(VersionError::MajorRange);
    }
    if minor > 0xF {
        return Err(VersionError::MinorRange);
    }
    if revision > 0xFF {
        return Err(VersionError::RevisionRange);
    }

    Ok(Version { major, minor, build, revision })
}

/// The module flags `names` of a module of `kind`, which may add flags but not
/// make the module another kind.
fn module_flags(text: &str, names: Vec<Spanned<String>>, kind: ModuleKind) -> Result<ModuleFlags, ManifestErrorKind> {
    let location = names.first().map(|name| Location::at(text, name.span().start));
    let given: ModuleFlags = flags(text, ManifestKey::ModuleFlags, names)?;

    let kind_flags = given.intersection(ModuleKind::FLAGS);
    if !kind_flags.is_empty() && kind_flags != kind.module_flags() {
        return Err(ManifestErrorKind::ContradictsKind { location, given: kind_flags, kind });
    }

    Ok(given | kind.module_flags())
}

/// Union of flag names or packed `0xHEX` values.
fn flags<F>(text: &str, key: ManifestKey, names: Vec<Spanned<String>>) -> Result<F, ManifestErrorKind>
where
    F: Flags<Bits = u32>,
{
    names.into_iter().try_fold(F::empty(), |flags, name| {
        let flag = match name.get_ref().strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok().map(F::from_bits_retain),
            None => F::from_name(name.get_ref()),
        };
        flag.map(|flag| flags.union(flag)).ok_or_else(|| ManifestErrorKind::InvalidFlag {
            key,
            location: Location::at(text, name.span().start),
            name: name.into_inner(),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<Manifest, ManifestErrorKind> {
        parse_with_warnings(text).map(|(manifest, _)| manifest)
    }

    fn parse_with_warnings(text: &str) -> Result<(Manifest, Vec<ManifestWarning>), ManifestErrorKind> {
        Manifest::parse(Path::new("xex.toml"), text, ModuleKind::Title, false).map_err(|error| error.kind)
    }

    fn parse_kind(text: &str, kind: ModuleKind) -> Result<Manifest, ManifestErrorKind> {
        Manifest::parse(Path::new("xex.toml"), text, kind, false)
            .map(|(manifest, _)| manifest)
            .map_err(|error| error.kind)
    }

    #[test]
    fn an_empty_manifest_changes_no_default() {
        for kind in [ModuleKind::Title, ModuleKind::TitleDll, ModuleKind::SystemModule] {
            assert_eq!(parse_kind("", kind).unwrap(), Manifest::new(kind, false));
        }
    }

    #[test]
    fn module_flags_add_to_the_kind_and_cannot_change_it() {
        let system = parse_kind("module_flags = [\"EXPORTS_TO_TITLE\"]", ModuleKind::SystemModule).unwrap();
        assert_eq!(system.module_flags, ModuleFlags::DLL | ModuleFlags::EXPORTS_TO_TITLE);

        let error = parse_kind("module_flags = [\"DLL\"]", ModuleKind::TitleDll).unwrap_err();
        assert_eq!(
            error,
            ManifestErrorKind::ContradictsKind {
                location: Some(Location { line: 1, column: 17 }),
                given: ModuleFlags::DLL,
                kind: ModuleKind::TitleDll,
            }
        );
        assert_eq!(
            error.to_string(),
            "line 1, column 17: module_flags = [\"DLL\"] makes a system module, but the rule xbox360_title_dll makes a title DLL; remove module_flags or use xbox360_system_module"
        );
    }

    #[test]
    fn every_key_maps_to_its_header_field() {
        let manifest = parse(
            r#"
title_id = 0x48454C4F
media_id = 0x12345678
load_address = 0x91F00000
version = "2.0.21256.0"
base_version = "0x20000000"
image_flags = ["SMALL_PAGES", "0x40000000"]
module_flags = ["TITLE", "EXPORTS_TO_TITLE"]
bounding_path = '\Device\Harddisk0\Partition1\DEVKIT\FlashEx\xbdm.xex'
compress = true
encrypt = "retail"
tls_slots = 32
[imports]
version = "2.0.17559.0"
min_version = "2.0.1888.0"
[exports]
module = "xbdm.xex"
min_version = "2.0.1861.0"
"#,
        )
        .unwrap();

        assert_eq!(
            manifest,
            Manifest {
                title_id: TitleId(0x4845_4C4F),
                media_id: MediaId(0x1234_5678),
                load_address: VirtualAddress(0x91F0_0000),
                version: Version { major: 2, minor: 0, build: 21256, revision: 0 },
                base_version: Version { major: 2, minor: 0, build: 0, revision: 0 },
                image_flags: ImageFlags::SMALL_PAGES | ImageFlags::from_bits_retain(0x4000_0000),
                module_flags: ModuleFlags::TITLE | ModuleFlags::EXPORTS_TO_TITLE,
                bounding_path: Some(
                    BoundingPath::new(r"\Device\Harddisk0\Partition1\DEVKIT\FlashEx\xbdm.xex").unwrap()
                ),
                compress: true,
                encryption_target: Some(EncryptionTarget::Retail),
                imports: ImportVersions {
                    version: Version { major: 2, minor: 0, build: 17559, revision: 0 },
                    min_version: Version { major: 2, minor: 0, build: 1888, revision: 0 },
                },
                exports: Some(ExportSettings {
                    library: ExportLibrary::System(&LIBRARIES[2]),
                    min_version: DEFAULT_IMPORT_MIN_VERSION
                }),
                tls_slots: Some(32),
            }
        );
    }

    #[test]
    fn tls_slots_default_to_64_for_titles_only() {
        assert_eq!(parse("").unwrap().tls_slots, Some(DEFAULT_TITLE_TLS_SLOTS));
        assert_eq!(parse_kind("", ModuleKind::TitleDll).unwrap().tls_slots, None);
        assert_eq!(parse_kind("tls_slots = 8", ModuleKind::SystemModule).unwrap().tls_slots, Some(8));
        assert_eq!(parse("tls_slots = 0").unwrap().tls_slots, None);
    }

    #[test]
    fn exports_take_a_system_module_a_custom_id_or_no_id() {
        let library = |text| parse(text).unwrap().exports.unwrap().library;
        assert_eq!(library("[exports]\nmodule = \"xam.xex\""), ExportLibrary::System(&LIBRARIES[1]));
        let custom = library("[exports]\nlibrary_id = 0x12345678");
        assert_eq!(custom, ExportLibrary::Custom { library_id: 0x1234_5678 });
        assert_eq!(custom.table_id(), 0x1234_5678);
        let unidentified = library("[exports]\nmin_version = \"2.0.0.0\"");
        assert_eq!(unidentified, ExportLibrary::Unidentified);
        assert_eq!(unidentified.table_id(), 0);
    }

    #[test]
    fn the_load_address_decides_an_unset_page_size() {
        let small = |text| {
            let (manifest, warnings) = parse_with_warnings(text).unwrap();
            assert_eq!(warnings, [], "{text}");
            manifest.image_flags.contains(ImageFlags::SMALL_PAGES)
        };
        assert!(!small(""));
        assert!(!small("load_address = 0x8FFF0000"));
        assert!(small("load_address = 0x90000000"));
        assert!(small("load_address = 0x91D10000"));
    }

    #[test]
    fn a_relocatable_module_loads_where_it_can_move() {
        let parse = |text| {
            Manifest::parse(Path::new("xex.toml"), text, ModuleKind::TitleDll, true)
                .map(|(manifest, _)| (manifest.load_address.0, manifest.image_flags))
                .map_err(|error| error.kind)
        };

        assert_eq!(parse(""), Ok((0x9800_0000, ImageFlags::SMALL_PAGES)));
        assert_eq!(parse("load_address = 0x9FFF0000"), Ok((0x9FFF_0000, ImageFlags::SMALL_PAGES)));
        for (address, text) in [(0x8FFF_0000, "load_address = 0x8FFF0000"), (0xA000_0000, "load_address = 0xA0000000")]
        {
            assert_eq!(
                parse(text),
                Err(ManifestErrorKind::ImmovableLoadAddress {
                    address,
                    default: 0x9800_0000,
                    location: Some(Location { line: 1, column: 16 }),
                })
            );
        }
    }

    #[test]
    fn a_set_page_size_is_kept_with_a_warning_where_the_loader_refuses_it() {
        let at = |line, column| Some(Location { line, column });
        let cases = [
            (
                "image_flags = [\"SMALL_PAGES\"]",
                true,
                vec![ManifestWarning::PageSizeMismatch {
                    address: 0x8200_0000,
                    page_size: 0x1000,
                    required: 0x1_0000,
                    location: at(1, 16),
                }],
            ),
            (
                "load_address = 0x91D00000\npage_size = 0x10000",
                false,
                vec![ManifestWarning::PageSizeMismatch {
                    address: 0x91D0_0000,
                    page_size: 0x1_0000,
                    required: 0x1000,
                    location: at(2, 13),
                }],
            ),
            ("load_address = 0x91D00000\npage_size = 0x1000", true, vec![]),
            (
                "load_address = 0xA0000000",
                false,
                vec![ManifestWarning::LoadAddressOutsideImages { address: 0xA000_0000, location: at(1, 16) }],
            ),
            (
                "load_address = 0x10010000\npage_size = 0x1000",
                true,
                vec![ManifestWarning::LoadAddressOutsideImages { address: 0x1001_0000, location: at(1, 16) }],
            ),
        ];
        for (text, small, expected) in cases {
            let (manifest, warnings) = parse_with_warnings(text).unwrap();
            assert_eq!(manifest.image_flags.contains(ImageFlags::SMALL_PAGES), small, "{text}");
            assert_eq!(warnings, expected, "{text}");
        }
    }

    #[test]
    fn invalid_manifests_report_the_offending_value() {
        let at = |line, column| Location { line, column };
        let cases = [
            (
                "load_address = 0x82001000",
                ManifestErrorKind::UnalignedLoadAddress { address: 0x8200_1000, location: Some(at(1, 16)) },
            ),
            (
                "load_address = 0x91D01000",
                ManifestErrorKind::UnalignedLoadAddress { address: 0x91D0_1000, location: Some(at(1, 16)) },
            ),
            ("page_size = 0x2000", ManifestErrorKind::InvalidPageSize { page_size: 0x2000, location: at(1, 13) }),
            (
                "image_flags = [\"SMALL_PAGES\"]\npage_size = 0x10000",
                ManifestErrorKind::ConflictingPageSize { location: at(2, 13) },
            ),
            (
                "module_flags = [\"TITLE\", \"GAME\"]",
                ManifestErrorKind::InvalidFlag {
                    key: ManifestKey::ModuleFlags,
                    name: "GAME".to_string(),
                    location: at(1, 26),
                },
            ),
            (
                "[imports]\nmin_version = \"16.0.0.0\"",
                ManifestErrorKind::InvalidVersion {
                    key: ManifestKey::ImportsMinVersion,
                    value: "16.0.0.0".to_string(),
                    location: at(2, 15),
                    reason: VersionError::MajorRange,
                },
            ),
            (
                "version = \"1.2.3.4.5\"",
                ManifestErrorKind::InvalidVersion {
                    key: ManifestKey::Version,
                    value: "1.2.3.4.5".to_string(),
                    location: at(1, 11),
                    reason: VersionError::TooManyFields,
                },
            ),
            (
                "[exports]\nmodule = \"xboxkrnl.xex\"",
                ManifestErrorKind::UnknownExportModule { name: "xboxkrnl.xex".to_string(), location: at(2, 10) },
            ),
            (
                "[exports]\nmodule = \"xbdm.xex\"\nlibrary_id = 0x12345678",
                ManifestErrorKind::ConflictingExportLibrary { location: at(3, 14) },
            ),
            (
                "bounding_path = \"\"",
                ManifestErrorKind::InvalidBoundingPath { value: String::new(), location: at(1, 17) },
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(parse(text).unwrap_err(), expected, "{text}");
        }
    }

    #[test]
    fn schema_errors_report_their_location() {
        let cases = [
            ("title_id = 1\ntitle = 2", at(2, 1)),
            ("[imports]\nversion = \"2.0.0.0\"\nmax_version = \"2.0.0.0\"", at(3, 1)),
            ("encrypt = \"xbox\"", at(1, 11)),
            ("title_id = 0x100000000", at(1, 12)),
            ("[exports]\nid = 0x12345678", at(2, 1)),
            ("[exports]\nlibrary_id = 0x100000000", at(2, 14)),
        ];
        for (text, expected) in cases {
            match parse(text).unwrap_err() {
                ManifestErrorKind::Parse { location, .. } => {
                    assert_eq!(location, Some(expected), "{text}")
                }
                other => panic!("{text}: expected a parse error, got {other:?}"),
            }
        }

        fn at(line: usize, column: usize) -> Location {
            Location { line, column }
        }
    }
}
