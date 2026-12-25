use std::fmt;

use xenon_types::VirtualAddress;
use xex2::opt::ModuleFlags;

/// What a module is. All three are XEX files; their module flags decide where
/// the loader puts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleKind {
    /// A game or application, which runs in a process of its own.
    Title,
    /// A DLL that a title loads into its process.
    TitleDll,
    /// A module in the system process, which stays when a title ends.
    SystemModule,
}

impl ModuleKind {
    /// The flags that tell the kinds apart.
    pub const FLAGS: ModuleFlags = ModuleFlags::TITLE.union(ModuleFlags::DLL);

    const ALL: [Self; 3] = [Self::Title, Self::TitleDll, Self::SystemModule];

    /// The kind that `--kind` calls `name`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    fn name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::TitleDll => "title-dll",
            Self::SystemModule => "system-module",
        }
    }

    /// The build rule that makes a module of this kind.
    pub fn rule(self) -> &'static str {
        match self {
            Self::Title => "xbox360_title",
            Self::TitleDll => "xbox360_title_dll",
            Self::SystemModule => "xbox360_system_module",
        }
    }

    pub fn module_flags(self) -> ModuleFlags {
        match self {
            Self::Title => ModuleFlags::TITLE,
            Self::TitleDll => Self::FLAGS,
            Self::SystemModule => ModuleFlags::DLL,
        }
    }

    /// The load address of a module whose manifest gives none. Two modules
    /// that are loaded at once need different ones, unless the system moves
    /// one that is `relocatable`, which it does only among 4 KB pages.
    pub fn load_address(self, relocatable: bool) -> VirtualAddress {
        match self {
            Self::Title => VirtualAddress(0x8200_0000),
            Self::TitleDll if relocatable => VirtualAddress(0x9800_0000),
            // As the linker of the Xbox 360 SDK.
            Self::TitleDll => VirtualAddress(0x8800_0000),
            Self::SystemModule => VirtualAddress(0x91C0_0000),
        }
    }
}

impl fmt::Display for ModuleKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Title => "a title",
            Self::TitleDll => "a title DLL",
            Self::SystemModule => "a system module",
        })
    }
}
