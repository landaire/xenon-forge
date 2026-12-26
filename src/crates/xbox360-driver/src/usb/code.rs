//! The numbers of the USB specification, each as a type of its own.

use core::num::NonZeroU16;

/// Defines a number that a device gives itself or that the specification
/// gives a meaning.
macro_rules! codes {
    ($(
        $(#[$meta:meta])*
        $name:ident($raw:ty) { $($(#[$constant_meta:meta])* $constant:ident = $value:literal,)* }
    )*) => {
        $(
            $(#[$meta])*
            #[repr(transparent)]
            #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
            pub struct $name($raw);

            impl $name {
                $($(#[$constant_meta])* pub const $constant: Self = Self($value);)*

                pub const fn new(raw: $raw) -> Self {
                    Self(raw)
                }

                pub const fn raw(self) -> $raw {
                    self.0
                }
            }

            impl $crate::print::Print for $name {
                fn word(self) -> u32 {
                    self.0.into()
                }
            }
        )*
    };
}

codes! {
    /// The number of an endpoint, with the direction in bit 7.
    EndpointAddress(u8) {
        /// The endpoint for control transfers, which every device has.
        DEFAULT = 0,
    }

    InterfaceNumber(u8) {}

    /// One of the settings of an interface, each with its own endpoints.
    AlternateSetting(u8) {}

    /// The release number of a device, in binary-coded decimal.
    DeviceRelease(u16) {}

    /// The class of an interface.
    ClassCode(u8) {
        AUDIO = 1,
        COMMUNICATIONS = 2,
        /// Human interface devices: keyboards, mice and gamepads.
        HID = 3,
        MASS_STORAGE = 8,
        COMMUNICATIONS_DATA = 10,
        VENDOR = 255,
    }

    /// The subclass of an interface. Its meaning depends on the class.
    SubclassCode(u8) {}

    /// The protocol of an interface. Its meaning depends on the class.
    ProtocolCode(u8) {
        /// Of the class [`ClassCode::HID`].
        KEYBOARD = 1,
        /// Of the class [`ClassCode::HID`].
        MOUSE = 2,
    }

    VendorId(u16) {}

    ProductId(u16) {}

    /// How often the kernel polls an interrupt endpoint, in the unit of the
    /// device's speed.
    Interval(u8) {}

    /// The code of a request to the default endpoint. A standard one has the
    /// same meaning for every device.
    RequestCode(u8) {
        CLEAR_FEATURE = 1,
        SET_FEATURE = 3,
        GET_DESCRIPTOR = 6,
        SET_INTERFACE = 11,
    }
}

impl EndpointAddress {
    /// Whether the device sends on it.
    pub const fn is_input(self) -> bool {
        self.0 & 0x80 != 0
    }
}

/// The largest packet of an endpoint, in bytes.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PacketSize(NonZeroU16);

impl PacketSize {
    /// The size in the low 11 bits of `wMaxPacketSize`. `None` for 0.
    pub(super) const fn from_field(field: u16) -> Option<Self> {
        match NonZeroU16::new(field & 0x7ff) {
            Some(size) => Some(Self(size)),
            None => None,
        }
    }

    pub const fn bytes(self) -> usize {
        self.0.get() as usize
    }
}

/// The transfer types of [`Endpoint`](super::Endpoint)s. An isochronous
/// endpoint needs other transfers, and one for control transfers beside the
/// default one is not supported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransferType {
    Bulk = 2,
    Interrupt = 3,
}

impl TransferType {
    /// The type in the low 2 bits of `bmAttributes`.
    pub(super) const fn from_attributes(attributes: u8) -> Option<Self> {
        match attributes & 3 {
            2 => Some(Self::Bulk),
            3 => Some(Self::Interrupt),
            _ => None,
        }
    }
}

/// A 16-bit field of USB, which is little-endian.
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LittleEndian16([u8; 2]);

impl LittleEndian16 {
    pub const fn new(value: u16) -> Self {
        Self(value.to_le_bytes())
    }

    pub const fn get(self) -> u16 {
        u16::from_le_bytes(self.0)
    }
}

/// [`In`] or [`Out`]: the direction of an endpoint, as the console sees it.
pub trait Direction: sealed::Direction {}

/// The device sends.
#[derive(Debug, Clone, Copy)]
pub enum In {}

/// The device receives.
#[derive(Debug, Clone, Copy)]
pub enum Out {}

impl Direction for In {}
impl Direction for Out {}

pub(super) mod sealed {
    pub trait Direction {
        /// The direction as `UsbdGetEndpointDescriptor` takes it, and as
        /// bit 7 of an endpoint address.
        const RAW: u8;
    }

    impl Direction for super::In {
        const RAW: u8 = 1;
    }

    impl Direction for super::Out {
        const RAW: u8 = 0;
    }
}
