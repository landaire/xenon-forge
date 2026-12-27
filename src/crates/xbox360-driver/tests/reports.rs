//! A driver that prints input reports, as the examples of xenonite do, in
//! every order of the kernel's calls.

mod simulation;

use simulation::GAMEPAD;
use simulation::Interface;
use simulation::KEYBOARD;
use simulation::SECOND_GAMEPAD;
use simulation::interrupt;
use xbox360_driver::Failure;
use xbox360_driver::debug_print;
use xbox360_driver::usb;
use xbox360_driver::usb::ClassCode;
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

const DEVICES: usize = 4;

struct Reports;

struct Reader {
    input: Input<Reports>,
}

impl usb::Driver for Reports {
    const LIMITS: Limits = Limits {
        devices: DEVICES,
        endpoints: 1,
        transfers: 1,
        transfer_size: 64,
        timers: 0,
        control: false,
    };

    type Device = Reader;

    fn load() -> Result<Self, Failure> {
        debug_print!("ready\n");

        Ok(Self)
    }

    fn supports(
        &mut self,
        device: &DeviceDescriptor,
        interface: Option<&InterfaceDescriptor>,
    ) -> bool {
        let Some(interface) = interface else {
            return false;
        };
        if interface.class() != ClassCode::HID || interface.protocol() == ProtocolCode::KEYBOARD {
            return false;
        }

        debug_print!(
            "%04X:%04X interface %u\n",
            device.vendor(),
            device.product(),
            interface.number()
        );
        true
    }

    fn add(&mut self, offer: Offer<'_, Self>) {
        let Some(descriptor) = offer.endpoint::<In>(TransferType::Interrupt, 0) else {
            return;
        };
        let input = match offer.open(descriptor) {
            Ok(input) => input,
            Err(error) => {
                debug_print!(
                    "%02X not opened %08X\n",
                    descriptor.address(),
                    error.status()
                );
                return;
            }
        };

        if let Some(transfer) = offer.transfer() {
            input.read_packet(transfer);
        }
        offer.accept(Reader { input });
    }

    fn completed(
        &mut self,
        device: &mut Connection<'_, Self>,
        transfer: Transfer<Self>,
        result: Result<(), Failure>,
    ) {
        if let Err(failure) = result {
            debug_print!("failed %08X\n", failure);
            return;
        }

        for byte in transfer.data() {
            debug_print!("%02X ", *byte);
        }
        debug_print!("\n");
        device.input.read_packet(transfer);
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        debug_print!("removed\n");
    }
}

usb::driver!(Reports);
xbox360_driver::module!(Reports);

const FOUND: &str = "1209:0001 interface 0\n";

fn check_output() {
    simulation::plug_in(0, &[GAMEPAD]);
    simulation::succeed(0, 8);
    simulation::succeed(0, 6);
    simulation::finish();
    assert_eq!(
        simulation::take_output(),
        format!("{FOUND}80 80 80 80 08 00 11 22 \n80 80 80 80 08 00 \nremoved\n"),
        "removed while a read runs"
    );

    simulation::plug_in(0, &[GAMEPAD]);
    simulation::unplug(0);
    simulation::succeed(0, 8);
    simulation::finish();
    assert_eq!(
        simulation::take_output(),
        format!("{FOUND}removed\n"),
        "a read ends after the removal"
    );

    simulation::plug_in(0, &[GAMEPAD]);
    simulation::fail_transfer(0, 3);
    assert_eq!(simulation::running(), 0);
    simulation::finish();
    assert_eq!(
        simulation::take_output(),
        format!("{FOUND}failed C0000001\nremoved\n"),
        "a read fails"
    );

    simulation::plug_in_without_endpoint(0, &[GAMEPAD]);
    assert!(!simulation::is_plugged(0));
    assert_eq!(
        simulation::take_output(),
        format!("{FOUND}81 not opened C000009A\n"),
        "the endpoint cannot be opened"
    );

    simulation::plug_in(0, &[GAMEPAD, KEYBOARD, SECOND_GAMEPAD]);
    simulation::succeed(1, 2);
    simulation::finish();
    assert_eq!(
        simulation::take_output(),
        format!("{FOUND}1209:0001 interface 2\n80 80 \nremoved\nremoved\n"),
        "a device with three interfaces"
    );
}

/// Packets that are empty stop the kernel, and longer ones than a transfer
/// would be written behind its buffer.
fn check_packet_sizes() {
    const EMPTY: Interface = Interface {
        endpoints: &[interrupt(0x81, 0)],
        ..GAMEPAD
    };
    const LONG: Interface = Interface {
        endpoints: &[interrupt(0x81, 65)],
        ..GAMEPAD
    };

    for interface in [EMPTY, LONG] {
        simulation::plug_in(0, &[interface]);
        assert!(!simulation::is_plugged(0));
        assert_eq!(
            simulation::take_output(),
            format!("{FOUND}81 not opened C000000D\n")
        );
    }
}

#[test]
fn a_driver_that_prints_reports() {
    simulation::load(__driver_module_enter, 1);
    assert_eq!(simulation::take_output(), "ready\n");

    simulation::check_room(DEVICES);
    simulation::take_output();
    check_output();
    check_packet_sizes();

    let steps = simulation::steps(if cfg!(miri) { 2 } else { 5 });
    let sequences = simulation::run_sequences(steps, || drop(simulation::take_output()));
    println!("{sequences} sequences of {steps} steps");
    simulation::check_room(DEVICES);
}
