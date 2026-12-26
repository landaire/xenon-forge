//! The descriptors of a device. Their fields are bytes, so a reference to
//! one is valid at every address.

use core::marker::PhantomData;

use super::code::AlternateSetting;
use super::code::ClassCode;
use super::code::DeviceRelease;
use super::code::Direction;
use super::code::EndpointAddress;
use super::code::InterfaceNumber;
use super::code::Interval;
use super::code::LittleEndian16;
use super::code::PacketSize;
use super::code::ProductId;
use super::code::ProtocolCode;
use super::code::SubclassCode;
use super::code::TransferType;
use super::code::VendorId;
use super::raw::RawEndpointDescriptor;

/// The descriptor of a device.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct DeviceDescriptor {
    length: u8,
    descriptor_type: u8,
    usb_release: LittleEndian16,

    class: ClassCode,
    subclass: SubclassCode,
    protocol: ProtocolCode,
    max_packet_size: u8,

    vendor: LittleEndian16,
    product: LittleEndian16,
    release: LittleEndian16,

    manufacturer_string: u8,
    product_string: u8,
    serial_number_string: u8,
    configurations: u8,
}

impl DeviceDescriptor {
    pub const fn vendor(&self) -> VendorId {
        VendorId::new(self.vendor.get())
    }

    pub const fn product(&self) -> ProductId {
        ProductId::new(self.product.get())
    }

    pub const fn release(&self) -> DeviceRelease {
        DeviceRelease::new(self.release.get())
    }
}

/// The descriptor of an interface of a device.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct InterfaceDescriptor {
    length: u8,
    descriptor_type: u8,
    number: InterfaceNumber,
    alternate_setting: AlternateSetting,
    endpoints: u8,
    class: ClassCode,
    subclass: SubclassCode,
    protocol: ProtocolCode,
    string: u8,
}

impl InterfaceDescriptor {
    pub const fn number(&self) -> InterfaceNumber {
        self.number
    }

    pub const fn alternate_setting(&self) -> AlternateSetting {
        self.alternate_setting
    }

    pub const fn class(&self) -> ClassCode {
        self.class
    }

    pub const fn subclass(&self) -> SubclassCode {
        self.subclass
    }

    pub const fn protocol(&self) -> ProtocolCode {
        self.protocol
    }
}

/// The descriptor of an endpoint of the direction `D`.
#[repr(transparent)]
#[derive(Debug, Clone, Copy)]
pub struct EndpointDescriptor<D: Direction> {
    raw: RawEndpointDescriptor,
    _direction: PhantomData<D>,
}

impl<D> EndpointDescriptor<D>
where
    D: Direction,
{
    /// `None` if the endpoint has the other direction.
    pub(super) fn from_raw(raw: &RawEndpointDescriptor) -> Option<&Self> {
        if raw.address >> 7 != D::RAW {
            return None;
        }

        // SAFETY: the type is a transparent wrapper of the raw descriptor.
        Some(unsafe { &*core::ptr::from_ref(raw).cast::<Self>() })
    }

    pub(super) const fn raw(&self) -> &RawEndpointDescriptor {
        &self.raw
    }

    pub const fn address(&self) -> EndpointAddress {
        EndpointAddress::new(self.raw.address)
    }

    /// `None` for a type that cannot be opened.
    pub const fn transfer_type(&self) -> Option<TransferType> {
        TransferType::from_attributes(self.raw.attributes)
    }

    /// `None` if the device gives the size 0.
    pub const fn packet_size(&self) -> Option<PacketSize> {
        PacketSize::from_field(self.raw.max_packet_size.get())
    }

    pub const fn interval(&self) -> Interval {
        Interval::new(self.raw.interval)
    }
}

/// A descriptor in the bytes of a configuration descriptor. See
/// [`descriptors`].
#[derive(Debug, Clone, Copy)]
pub enum Descriptor<'a> {
    Interface(&'a InterfaceDescriptor),
    Endpoint(AnyEndpointDescriptor<'a>),
    /// Any other, with its length and type in the first two bytes.
    Other(&'a [u8]),
}

/// The descriptor of an endpoint of either direction.
#[derive(Debug, Clone, Copy)]
pub struct AnyEndpointDescriptor<'a>(&'a RawEndpointDescriptor);

impl<'a> AnyEndpointDescriptor<'a> {
    /// The descriptor if the endpoint has the direction `D`.
    pub fn direction<D>(self) -> Option<&'a EndpointDescriptor<D>>
    where
        D: Direction,
    {
        EndpointDescriptor::from_raw(self.0)
    }

    /// `None` for a type that cannot be opened.
    pub const fn transfer_type(self) -> Option<TransferType> {
        TransferType::from_attributes(self.0.attributes)
    }
}

/// The descriptors in the bytes that a device sent for its configuration
/// descriptor, up to the first that is damaged or cut off.
pub fn descriptors(bytes: &[u8]) -> Descriptors<'_> {
    Descriptors { bytes }
}

/// The iterator of [`descriptors`].
#[derive(Debug, Clone)]
pub struct Descriptors<'a> {
    bytes: &'a [u8],
}

impl<'a> Iterator for Descriptors<'a> {
    type Item = Descriptor<'a>;

    fn next(&mut self) -> Option<Descriptor<'a>> {
        const INTERFACE: u8 = 4;
        const ENDPOINT: u8 = 5;

        let length = usize::from(*self.bytes.first()?);
        let (descriptor, rest) = self.bytes.split_at_checked(length)?;
        let descriptor_type = *descriptor.get(1)?;
        self.bytes = rest;

        Some(match descriptor_type {
            INTERFACE if length >= size_of::<InterfaceDescriptor>() => {
                // SAFETY: the bytes are there, and every byte is a valid
                // value of each field.
                Descriptor::Interface(unsafe { &*descriptor.as_ptr().cast() })
            }
            ENDPOINT if length >= size_of::<RawEndpointDescriptor>() => {
                // SAFETY: as for an interface.
                Descriptor::Endpoint(AnyEndpointDescriptor(unsafe {
                    &*descriptor.as_ptr().cast()
                }))
            }
            _ => Descriptor::Other(descriptor),
        })
    }
}

const _: () = {
    assert!(size_of::<DeviceDescriptor>() == 0x12);
    assert!(size_of::<InterfaceDescriptor>() == 9);
    assert!(align_of::<DeviceDescriptor>() == 1);
    assert!(align_of::<InterfaceDescriptor>() == 1);
    assert!(align_of::<RawEndpointDescriptor>() == 1);
};

#[cfg(test)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::super::code::In;
    use super::super::code::Out;
    use super::*;

    /// The data interface of a CDC-ECM adapter, whose second setting has the
    /// endpoints.
    const CONFIGURATION: [u8; 41] = [
        9, 2, 41, 0, 2, 1, 0, 0x80, 50, // configuration
        9, 4, 1, 0, 0, 10, 0, 0, 0, // interface 1, setting 0
        9, 4, 1, 1, 2, 10, 0, 0, 0, // setting 1
        7, 5, 0x82, 2, 0x40, 0x00, 0, // endpoint 82, 64 bytes
        7, 5, 0x03, 2, 0x00, 0x02, 0, // endpoint 03, 512 bytes
    ];

    #[test]
    fn a_configuration_gives_its_descriptors_in_order() {
        let mut settings = Vec::new();
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();

        for descriptor in descriptors(&CONFIGURATION) {
            match descriptor {
                Descriptor::Interface(interface) => {
                    settings.push((
                        interface.number().raw(),
                        interface.alternate_setting().raw(),
                    ));
                }
                Descriptor::Endpoint(endpoint) => {
                    assert_eq!(endpoint.transfer_type(), Some(TransferType::Bulk));
                    if let Some(input) = endpoint.direction::<In>() {
                        inputs.push((input.address().raw(), input.packet_size().unwrap().bytes()));
                    }
                    if let Some(output) = endpoint.direction::<Out>() {
                        outputs.push((
                            output.address().raw(),
                            output.packet_size().unwrap().bytes(),
                        ));
                    }
                }
                Descriptor::Other(bytes) => assert_eq!(bytes[1], 2),
            }
        }

        assert_eq!(settings, [(1, 0), (1, 1)]);
        assert_eq!(inputs, [(0x82, 64)]);
        assert_eq!(outputs, [(0x03, 512)]);
    }

    #[test]
    fn damaged_configurations_end_early() {
        for length in 0..CONFIGURATION.len() {
            let whole = [9, 18, 27, 34, 41]
                .iter()
                .filter(|&&end| end <= length)
                .count();
            assert_eq!(descriptors(&CONFIGURATION[..length]).count(), whole);
        }

        assert_eq!(descriptors(&[0, 5, 0]).count(), 0);
        assert_eq!(descriptors(&[1, 5]).count(), 0);
        assert!(matches!(
            descriptors(&[3, 5, 0x81]).next(),
            Some(Descriptor::Other(_))
        ));
    }
}
