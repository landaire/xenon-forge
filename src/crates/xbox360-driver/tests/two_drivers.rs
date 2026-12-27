//! A module with two drivers, whose buffers have different sizes, in every
//! order of the kernel's calls.

mod simulation;

use simulation::REPORT;
use xbox360_driver::Failure;
use xbox360_driver::usb;
use xbox360_driver::usb::Connection;
use xbox360_driver::usb::DeviceDescriptor;
use xbox360_driver::usb::In;
use xbox360_driver::usb::Input;
use xbox360_driver::usb::InterfaceDescriptor;
use xbox360_driver::usb::Limits;
use xbox360_driver::usb::Offer;
use xbox360_driver::usb::ProtocolCode;
use xbox360_driver::usb::Transfer;
use xbox360_driver::usb::TransferType;

/// Reads the reports of the interfaces with this protocol.
struct Reader<const PROTOCOL: u8, const SIZE: usize>;

type Keyboards = Reader<1, 8>;
type Gamepads = Reader<0, 64>;

struct Device<const PROTOCOL: u8, const SIZE: usize> {
    input: Input<Reader<PROTOCOL, SIZE>>,
    /// Tells the device objects of the two drivers apart.
    protocol: u8,
}

const DEVICES: usize = 2;

impl<const PROTOCOL: u8, const SIZE: usize> usb::Driver for Reader<PROTOCOL, SIZE> {
    const LIMITS: Limits = Limits {
        devices: DEVICES,
        endpoints: 1,
        transfers: 2,
        transfer_size: SIZE,
        timers: 0,
        control: false,
    };

    type Device = Device<PROTOCOL, SIZE>;

    fn load() -> Result<Self, Failure> {
        Ok(Self)
    }

    fn supports(
        &mut self,
        _device: &DeviceDescriptor,
        interface: Option<&InterfaceDescriptor>,
    ) -> bool {
        interface.is_some_and(|interface| interface.protocol() == ProtocolCode::new(PROTOCOL))
    }

    fn add(&mut self, offer: Offer<'_, Self>) {
        let descriptor = offer.endpoint::<In>(TransferType::Interrupt, 0).unwrap();
        let Ok(input) = offer.open(descriptor) else {
            return;
        };

        input.read(offer.transfer().unwrap());
        input.read_packet(offer.transfer().unwrap());
        offer.accept(Device {
            input,
            protocol: PROTOCOL,
        });
    }

    fn completed(
        &mut self,
        device: &mut Connection<'_, Self>,
        transfer: Transfer<Self>,
        result: Result<(), Failure>,
    ) {
        assert_eq!(device.protocol, PROTOCOL);
        assert_eq!(transfer.capacity(), SIZE);
        assert!(
            transfer
                .data()
                .iter()
                .eq(REPORT.iter().cycle().take(transfer.data().len()))
        );

        if result.is_ok() {
            device.input.read_packet(transfer);
        }
    }
}

usb::driver!(Keyboards);
usb::driver!(Gamepads);
xbox360_driver::module!(Keyboards, Gamepads);

#[test]
fn two_drivers_in_a_module() {
    simulation::load(__driver_module_enter, 2);
    simulation::check_room(DEVICES);

    let steps = simulation::steps(if cfg!(miri) { 2 } else { 4 });
    let sequences = simulation::run_sequences(steps, || ());
    println!("{sequences} sequences of {steps} steps");
    simulation::check_room(DEVICES);
}
