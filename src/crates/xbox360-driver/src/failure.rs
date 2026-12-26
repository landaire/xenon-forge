use core::fmt;

use xbox360_sys::status::KernelError;
use xbox360_sys::status::NtStatus;

/// A status of the kernel that is a failure. [`KernelError`] has names for
/// the common ones; this type keeps the number, which takes less code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Failure(NtStatus);

impl Failure {
    /// `STATUS_UNSUCCESSFUL`.
    pub const UNSUCCESSFUL: Self = Self(NtStatus(0xc000_0001));
    /// `STATUS_INVALID_PARAMETER`.
    pub const INVALID_PARAMETER: Self = Self(NtStatus(0xc000_000d));
    /// `STATUS_INSUFFICIENT_RESOURCES`: no memory, or no free block.
    pub const INSUFFICIENT_RESOURCES: Self = Self(NtStatus(0xc000_009a));
    /// `STATUS_CANCELLED`: the endpoint of a transfer was closed.
    pub const CANCELLED: Self = Self(NtStatus(0xc000_0120));

    /// `Ok` for a success or informational status.
    pub const fn check(status: NtStatus) -> Result<(), Self> {
        if status.is_success() {
            Ok(())
        } else {
            Err(Self(status))
        }
    }

    pub const fn status(self) -> NtStatus {
        self.0
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "kernel status {:#010x}", self.0.0)
    }
}

impl core::error::Error for Failure {}

impl From<KernelError> for Failure {
    fn from(error: KernelError) -> Self {
        Self(error.status())
    }
}
