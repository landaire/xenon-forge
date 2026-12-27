//! Debug output with the kernel's own formatting, which adds no formatting
//! code to the module.

use core::ffi::CStr;

use xbox360_sys::status::NtStatus;

use crate::Failure;

/// Prints to the debug output, with the conversions of the kernel's
/// `DbgPrint` for whole numbers: `%d`, `%i`, `%u`, `%x`, `%X` and `%c`, with
/// flags and a width. The format is checked against the arguments when the
/// program is compiled. There are at most seven arguments, each a [`Print`].
///
/// ```
/// # #[unsafe(no_mangle)]
/// # extern "C" fn SimulationPrint(_: *const u8, _: *const u32, _: usize) {}
/// use xbox360_driver::debug_print;
///
/// debug_print!("found %04X:%04X\n", 0x1209_u16, 1_u16);
/// ```
///
/// ```compile_fail,E0080
/// xbox360_driver::debug_print!("found %04X:%04X\n", 0x1209_u16);
/// ```
///
/// ```compile_fail,E0080
/// xbox360_driver::debug_print!("found %s\n", 0x1209_u16);
/// ```
#[macro_export]
macro_rules! debug_print {
    ($format:literal $(, $argument:expr)* $(,)?) => {{
        const ARGUMENTS: &[&str] = &[$(::core::stringify!($argument)),*];
        const FORMAT: &::core::ffi::CStr =
            $crate::print::checked(::core::concat!($format, "\0"), ARGUMENTS.len());

        $crate::__print!(FORMAT $(, $crate::print::Print::word($argument))*);
    }};
}

/// Prints a text to the debug output as it is, such as a line that the program
/// has put together with [`core::fmt::Write`]. The kernel ends it at a NUL and
/// after 512 bytes.
#[cfg(any(target_os = "xbox360", xbox360_docs))]
pub fn debug_print_text(text: &str) {
    // SAFETY: `%.*s` takes the length and the address of a text.
    unsafe {
        crate::sys::xboxkrnl::DbgPrint(c"%.*s".as_ptr().cast(), text.len() as u32, text.as_ptr());
    }
}

/// As on the console.
#[cfg(not(any(target_os = "xbox360", xbox360_docs)))]
pub fn debug_print_text(text: &str) {
    let text = text.split('\0').next().unwrap_or_default();
    let format = std::ffi::CString::new(text.replace('%', "%%")).unwrap_or_default();

    print(&format, &[]);
}

/// A value that [`debug_print!`](crate::debug_print!) prints as a whole
/// number of 32 bits.
pub trait Print {
    fn word(self) -> u32;
}

macro_rules! integers {
    ($($type:ty),*) => {
        $(
            impl Print for $type {
                fn word(self) -> u32 {
                    self as u32
                }
            }
        )*
    };
}

integers!(u8, u16, u32, usize, i32, char);

impl Print for NtStatus {
    fn word(self) -> u32 {
        self.0
    }
}

impl Print for Failure {
    fn word(self) -> u32 {
        self.status().0
    }
}

/// The format as a C string. Stops the compilation unless each of its
/// conversions takes one of `arguments` whole numbers of 32 bits.
#[doc(hidden)]
pub const fn checked(format: &'static str, arguments: usize) -> &'static CStr {
    let bytes = format.as_bytes();
    let mut conversions = 0;
    let mut index = 0;

    // The NUL at the end stops the search for a conversion.
    while index < bytes.len() {
        if bytes[index] == b'%' {
            index += 1;
            if bytes[index] != b'%' {
                while matches!(bytes[index], b'0'..=b'9' | b'-' | b'+' | b' ' | b'#') {
                    index += 1;
                }
                assert!(
                    matches!(bytes[index], b'd' | b'i' | b'u' | b'x' | b'X' | b'c'),
                    "the conversions are %d, %i, %u, %x, %X and %c"
                );
                conversions += 1;
            }
        }
        index += 1;
    }

    assert!(
        conversions == arguments,
        "the format has another number of conversions than there are arguments"
    );
    assert!(conversions <= 7, "there are more than seven arguments");

    match CStr::from_bytes_with_nul(bytes) {
        Ok(format) => format,
        Err(_) => panic!("the format has a NUL in it"),
    }
}

#[cfg(any(target_os = "xbox360", xbox360_docs))]
#[doc(hidden)]
#[macro_export]
macro_rules! __print {
    ($format:ident $(, $word:expr)*) => {
        // SAFETY: the format is a C string with one conversion of 32 bits for
        // each argument.
        unsafe { $crate::sys::xboxkrnl::DbgPrint($format.as_ptr().cast() $(, $word)*) }
    };
}

#[cfg(not(any(target_os = "xbox360", xbox360_docs)))]
#[doc(hidden)]
#[macro_export]
macro_rules! __print {
    ($format:ident $(, $word:expr)*) => {
        $crate::print::print($format, &[$($word),*])
    };
}

/// Prints in a program for another system.
#[cfg(not(any(target_os = "xbox360", xbox360_docs)))]
#[doc(hidden)]
pub fn print(format: &CStr, words: &[u32]) {
    // SAFETY: the format is a C string, and the words are a slice.
    unsafe {
        crate::kernel::SimulationPrint(format.as_ptr().cast(), words.as_ptr(), words.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_keeps_its_text() {
        assert_eq!(checked("%02X%% %-4d%c\n\0", 3), c"%02X%% %-4d%c\n");
        assert_eq!(checked("text\0", 0), c"text");
    }

    #[test]
    #[should_panic(expected = "the conversions are")]
    fn a_format_ends_after_a_conversion() {
        checked("100%\0", 1);
    }

    #[test]
    #[should_panic(expected = "a NUL in it")]
    fn a_format_has_no_nul() {
        checked("a\0b\0", 0);
    }
}
