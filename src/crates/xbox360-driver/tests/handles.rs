//! A driver that does with its offers, endpoints and transfers whatever safe
//! code can do, in every order of the kernel's calls.

mod simulation;

use std::cell::Cell;
use std::cell::RefCell;
use std::num::NonZeroU16;

use simulation::GAMEPAD;
use simulation::choose;
use simulation::choose_next;
use xbox360_driver::Failure;
use xbox360_driver::module::Module;
use xbox360_driver::usb;
use xbox360_driver::usb::ClassCode;
use xbox360_driver::usb::Connection;
use xbox360_driver::usb::DeviceDescriptor;
use xbox360_driver::usb::EndpointAddress;
use xbox360_driver::usb::EndpointDescriptor;
use xbox360_driver::usb::In;
use xbox360_driver::usb::Input;
use xbox360_driver::usb::InterfaceDescriptor;
use xbox360_driver::usb::Limits;
use xbox360_driver::usb::Offer;
use xbox360_driver::usb::OpenError;
use xbox360_driver::usb::Out;
use xbox360_driver::usb::Output;
use xbox360_driver::usb::ProtocolCode;
use xbox360_driver::usb::Reason;
use xbox360_driver::usb::Recipient;
use xbox360_driver::usb::Request;
use xbox360_driver::usb::RequestCode;
use xbox360_driver::usb::RequestKind;
use xbox360_driver::usb::Transfer;
use xbox360_driver::usb::TransferType;

const DEVICES: usize = 3;
/// What the driver chooses to refuse an offer and keep its handles.
const REFUSE_AND_KEEP: usize = 4;
/// What it chooses when a transfer ends: to close its endpoints, and to read
/// with all transfers.
const CLOSE: usize = 2;
const READ_ALL: usize = 8;

const CLEAR_FEATURE: Request = Request {
    kind: RequestKind::Standard,
    recipient: Recipient::Endpoint,
    code: RequestCode::CLEAR_FEATURE,
    value: 0,
    index: 0x81,
};
const GET_DESCRIPTOR: Request = Request {
    kind: RequestKind::Standard,
    recipient: Recipient::Device,
    code: RequestCode::GET_DESCRIPTOR,
    value: 0x0200,
    index: 0,
};

struct Anything;

#[derive(Default)]
struct Device {
    input: Option<Input<Anything>>,
    output: Option<Output<Anything>>,
    /// Taken from the offer, to open the endpoint again.
    descriptor: Option<EndpointDescriptor<In>>,
    _live: Option<Live>,
}

/// One of the devices that are not dropped yet.
struct Live;

/// What the driver keeps over the removal of a device.
#[derive(Default)]
struct Kept {
    transfers: Vec<Transfer<Anything>>,
    inputs: Vec<Input<Anything>>,
    outputs: Vec<Output<Anything>>,
}

thread_local! {
    static KEPT: RefCell<Kept> = RefCell::default();
    static LIVE: Cell<usize> = const { Cell::new(0) };
}

impl Live {
    fn new() -> Self {
        LIVE.set(LIVE.get() + 1);

        Self
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        LIVE.set(LIVE.get() - 1);
    }
}

impl usb::Driver for Anything {
    const LIMITS: Limits = Limits::new(DEVICES)
        .with_endpoints(2)
        .with_transfers(2)
        .with_transfer_size(8)
        .with_control();

    type Device = Device;

    fn load(_module: Module) -> Result<Self, Failure> {
        Ok(Self)
    }

    fn supports(
        &mut self,
        _device: &DeviceDescriptor,
        interface: Option<&InterfaceDescriptor>,
    ) -> bool {
        interface.is_some_and(|interface| {
            interface.class() == ClassCode::HID && interface.protocol() != ProtocolCode::KEYBOARD
        })
    }

    fn add(&mut self, offer: Offer<'_, Self>) {
        let input = offer.endpoint::<In>(TransferType::Interrupt, 0).unwrap();
        let output = offer.endpoint::<Out>(TransferType::Interrupt, 0).unwrap();
        let mut device = Device {
            descriptor: Some(*input),
            _live: Some(Live::new()),
            ..Device::default()
        };

        // A place that an earlier device still uses a part of is not free.
        let transfers = [offer.transfer(), offer.transfer()];
        assert!(transfers.iter().all(Option::is_some));
        drop(transfers);

        match choose(7) {
            // Reads and accepts.
            0 => {
                device.input = offer.open(input).ok();
                let opened = offer.open(output);
                assert!(!matches!(opened, Err(OpenError::NoFreeEndpoint { .. })));
                device.output = opened.ok();
                if let (Some(input), Some(transfer)) = (&device.input, offer.transfer()) {
                    input.read_packet(transfer);
                }
                offer.accept(device);
            }
            // Refuses at once.
            1 => (),
            // Refuses while a read runs.
            2 => {
                if let (Ok(input), Some(transfer)) = (offer.open(input), offer.transfer()) {
                    input.read(transfer);
                }
            }
            // Never answers.
            3 => {
                device.input = offer.open(input).ok();
                #[expect(
                    clippy::forget_non_drop,
                    reason = "the kernel gets its answer even if the offer gains a destructor"
                )]
                std::mem::forget(offer);
            }
            // Refuses, but keeps the endpoint and a transfer.
            REFUSE_AND_KEEP => {
                let input = offer.open(input).ok();
                let transfer = offer.transfer();
                KEPT.with_borrow_mut(|kept| {
                    kept.inputs.extend(input);
                    kept.transfers.extend(transfer);
                });
            }
            // Accepts without an endpoint, and asks the device something.
            5 => {
                let transfer = offer.transfer().unwrap();
                let device = offer.accept(device);
                let length = NonZeroU16::new(8).unwrap();
                device
                    .request_data(transfer, GET_DESCRIPTOR, length)
                    .unwrap();
            }
            // Accepts and forgets the endpoint, which only the removal closes.
            _ => {
                let input = offer.open(input).ok();
                if let (Some(input), Some(transfer)) = (&input, offer.transfer()) {
                    input.read(transfer);
                }
                KEPT.with_borrow_mut(|kept| kept.inputs.extend(input));
                offer.accept(device);
            }
        }
    }

    fn completed(
        &mut self,
        device: &mut Connection<'_, Self>,
        mut transfer: Transfer<Self>,
        result: Result<(), Failure>,
    ) {
        assert_ne!(LIVE.get(), 0);
        if transfer.endpoint().is_some_and(EndpointAddress::is_input) {
            let length = transfer.data().len();
            assert_eq!(transfer.data(), &simulation::REPORT[..length]);
        }
        // The simulation cancels after a byte at most.
        assert!(result != Err(Failure::CANCELLED) || transfer.data().len() <= 1);
        assert_eq!(
            transfer.request().is_some(),
            transfer.endpoint() == Some(EndpointAddress::DEFAULT)
        );

        match choose(10) {
            // Reads on, after an error too.
            0 => {
                if let Some(input) = &device.input {
                    if result.is_err() {
                        input.reset();
                    }
                    input.read_packet(transfer);
                }
            }
            1 => drop(transfer),
            CLOSE => {
                device.input = None;
                device.output = None;
            }
            3 => KEPT.with_borrow_mut(|kept| kept.transfers.push(transfer)),
            4 => {
                transfer.fill(&[1, 2, 3]).unwrap();
                if let Some(output) = &device.output {
                    output.write(transfer).unwrap();
                }
            }
            5 => {
                transfer.fill(&[]).unwrap();
                device.request(transfer, CLEAR_FEATURE).unwrap();
            }
            // Keeps the endpoints over the removal.
            6 => KEPT.with_borrow_mut(|kept| {
                kept.inputs.extend(device.input.take());
                kept.outputs.extend(device.output.take());
            }),
            // Uses what it kept, also of a device that is gone.
            7 => KEPT.with_borrow_mut(|kept| {
                transfer.fill(&[4]).unwrap();
                if let Some(output) = kept.outputs.last()
                    && let Err(returned) = output.write(transfer)
                {
                    assert_eq!(returned.reason, Reason::Removed);
                }
                if let (Some(input), Some(transfer)) = (kept.inputs.last(), kept.transfers.pop()) {
                    input.read(transfer);
                }
            }),
            // With all transfers at a time: one that runs is not free.
            READ_ALL => {
                if let Some(input) = &device.input {
                    input.read(transfer);
                    while let Some(transfer) = device.transfer() {
                        input.read(transfer);
                    }
                }
            }
            // Closes the endpoint and opens it again, which may have to wait.
            _ => {
                device.input = None;
                let descriptor = device.descriptor.unwrap();
                device.input = device.open(&descriptor).ok();
                if let Some(input) = &device.input {
                    input.read(transfer);
                }
            }
        }
    }
}

usb::driver!(Anything);
xbox360_driver::module!(Anything);

fn drop_kept() {
    KEPT.with_borrow_mut(|kept| *kept = Kept::default());
    assert_eq!(LIVE.get(), 0);
}

/// The place of a device is not used again while the driver has a handle of
/// it, be that an endpoint or a transfer.
fn check_kept_handles() {
    let forget_one: [fn(&mut Kept); 2] =
        [|kept| kept.transfers.clear(), |kept| kept.inputs.clear()];

    for forget in forget_one {
        choose_next(REFUSE_AND_KEEP);
        simulation::plug_in(0, &[GAMEPAD]);
        simulation::finish();

        KEPT.with_borrow_mut(forget);
        simulation::check_room(DEVICES - 1);
        drop_kept();
        simulation::check_room(DEVICES);
    }
}

/// A read is cancelled whose transfer had data before. `completed` looks at
/// its length.
fn check_cancelled_read() {
    simulation::set_high_speed(true);
    simulation::plug_in(0, &[GAMEPAD]);
    // Three ends are at least one of each transfer.
    for _ in 0..3 {
        choose_next(READ_ALL);
        simulation::succeed(0, 8);
    }
    choose_next(CLOSE);
    simulation::succeed(0, 8);
    simulation::end_all_closes();
    simulation::finish();
    simulation::set_high_speed(false);
}

#[test]
fn a_driver_that_does_anything() {
    simulation::load(__driver_module_enter, 1);
    simulation::check_room(DEVICES);
    check_kept_handles();
    check_cancelled_read();

    let steps = simulation::steps(if cfg!(miri) { 1 } else { 3 });
    let sequences = simulation::run_sequences(steps, drop_kept);
    println!("{sequences} sequences of {steps} steps");
    simulation::check_room(DEVICES);
}
