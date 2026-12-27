//! A driver that keeps the handles of a mailbox and an outlet over the removal
//! of their device, or mixes up its devices. The next device gets nothing of
//! it, and the threads that send learn that the device is gone.

mod simulation;

use std::cell::Cell;
use std::cell::RefCell;

use simulation::GAMEPAD;
use xbox360_driver::Failure;
use xbox360_driver::usb;
use xbox360_driver::usb::Connection;
use xbox360_driver::usb::DeviceDescriptor;
use xbox360_driver::usb::InterfaceDescriptor;
use xbox360_driver::usb::Limits;
use xbox360_driver::usb::Offer;
use xbox360_driver::usb::OpenMailbox;
use xbox360_driver::usb::OpenOutlet;
use xbox360_driver::usb::Out;
use xbox360_driver::usb::OutletReason;
use xbox360_driver::usb::Output;
use xbox360_driver::usb::PostError;
use xbox360_driver::usb::Receiver;
use xbox360_driver::usb::SendError;
use xbox360_driver::usb::Sender;
use xbox360_driver::usb::TooLong;
use xbox360_driver::usb::Transfer;
use xbox360_driver::usb::TransferType;

const DEVICES: usize = 3;

struct Adapter;

struct Device {
    _commands: Option<OpenMailbox<Adapter, u32, 2>>,
    _frames: Option<OpenOutlet<Adapter, 2>>,
}

/// What `add` does with the endpoint of a device.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    /// It opens both, and the device has them.
    Device,
    /// It opens both and keeps them itself.
    Keep,
    /// It opens the mailbox and keeps it itself.
    KeepMailbox,
    /// It keeps the endpoint.
    KeepOutput,
    /// It opens the outlet with the endpoint that it kept.
    TakeKept,
}

thread_local! {
    static WAY: Cell<Way> = const { Cell::new(Way::Device) };
    static KEPT: RefCell<Option<Device>> = const { RefCell::new(None) };
    static KEPT_OUTPUT: RefCell<Option<Output<Adapter>>> = const { RefCell::new(None) };
    static RECEIVED: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

usb::mailbox! {
    static REMOTE: Mailbox<Adapter, u32, 2>;
}
usb::outlet! {
    static FRAMES: Outlet<Adapter, 2>;
}

impl usb::Driver for Adapter {
    const LIMITS: Limits = Limits {
        devices: DEVICES,
        endpoints: 1,
        transfers: 2,
        transfer_size: 16,
        timers: 0,
        control: false,
    };

    type Device = Device;

    fn load() -> Result<Self, Failure> {
        Ok(Self)
    }

    fn supports(
        &mut self,
        _device: &DeviceDescriptor,
        interface: Option<&InterfaceDescriptor>,
    ) -> bool {
        interface.is_some()
    }

    fn add(&mut self, offer: Offer<'_, Self>) {
        let descriptor = offer.endpoint::<Out>(TransferType::Interrupt, 0).unwrap();
        let output = offer.open(descriptor).unwrap();
        let mut device = Device {
            _commands: None,
            _frames: None,
        };

        match WAY.get() {
            Way::Device => {
                device._commands = offer.mailbox(&REMOTE);
                device._frames = offer.outlet(&FRAMES, output).ok();
            }
            Way::Keep => KEPT.set(Some(Device {
                _commands: offer.mailbox(&REMOTE),
                _frames: offer.outlet(&FRAMES, output).ok(),
            })),
            Way::KeepMailbox => KEPT.set(Some(Device {
                _commands: offer.mailbox(&REMOTE),
                _frames: None,
            })),
            Way::KeepOutput => KEPT_OUTPUT.set(Some(output)),
            Way::TakeKept => {
                let other = KEPT_OUTPUT.take().unwrap();
                let refused = offer.outlet(&FRAMES, other).unwrap_err();
                assert_eq!(refused.reason, OutletReason::OtherDevice);
                KEPT_OUTPUT.set(Some(refused.output));
            }
        }

        offer.accept(device);
    }

    fn completed(
        &mut self,
        _device: &mut Connection<'_, Self>,
        _transfer: Transfer<Self>,
        _result: Result<(), Failure>,
    ) {
        panic!("a transfer of the outlet");
    }
}

impl Receiver<u32> for Adapter {
    fn received(&mut self, _device: &mut Connection<'_, Self>, message: u32) {
        RECEIVED.with_borrow_mut(|received| received.push(message));
    }
}

impl Sender for Adapter {
    fn send_failed(&mut self, _device: &mut Connection<'_, Self>, _failure: Failure) {
        panic!("no transfer has failed");
    }
}

usb::driver!(Adapter);
xbox360_driver::module!(Adapter);

fn call_queued() {
    while simulation::queued() != 0 {
        simulation::call_queued();
    }
}

fn check_kept_handles(way: Way) {
    WAY.set(way);
    simulation::plug_in(0, &[GAMEPAD]);
    // The next device opens neither.
    WAY.set(Way::KeepOutput);
    simulation::finish();

    // The threads learn it with the first call at the latest.
    REMOTE.post(1).unwrap();
    assert_eq!(FRAMES.send(&[&[1]]).is_ok(), way == Way::Keep);
    simulation::plug_in(0, &[GAMEPAD]);
    call_queued();
    assert_eq!(REMOTE.post(2), Err(PostError::Closed(2)));
    assert_eq!(FRAMES.send(&[&[2]]), Err(SendError::Closed));
    call_queued();
    assert_eq!(simulation::running(), 0);
    assert!(RECEIVED.take().is_empty());
    simulation::finish();
    KEPT_OUTPUT.set(None);
    WAY.set(Way::Device);

    // The place of the first device is not free before the handles are gone.
    simulation::check_room(DEVICES - 1);
    KEPT.set(None);
    simulation::check_room(DEVICES);
    simulation::plug_in(0, &[GAMEPAD]);
    REMOTE.post(3).unwrap();
    FRAMES.send(&[&[3]]).unwrap();
    call_queued();
    assert_eq!(RECEIVED.take(), [3]);
    assert_eq!(simulation::sent(0), [3]);
    simulation::finish();
}

fn check_endpoint_of_another_device() {
    WAY.set(Way::KeepOutput);
    simulation::plug_in(0, &[GAMEPAD]);
    WAY.set(Way::TakeKept);
    simulation::plug_in(1, &[GAMEPAD]);
    assert_eq!(FRAMES.send(&[&[1]]), Err(SendError::Closed));
    WAY.set(Way::Device);
    simulation::finish();
    KEPT_OUTPUT.set(None);
    simulation::check_room(DEVICES);
}

/// The endpoint has packets of 8 bytes.
fn check_short_packets() {
    simulation::plug_in(0, &[GAMEPAD]);
    FRAMES.send_short(&[&[1; 5], &[2; 2]], 9).unwrap();
    FRAMES.send_short(&[&[1; 5], &[2; 3]], 9).unwrap();
    call_queued();
    assert_eq!(simulation::sent(0), [1, 1, 1, 1, 1, 2, 2]);
    assert_eq!(simulation::sent(1), [1, 1, 1, 1, 1, 2, 2, 2, 9]);
    simulation::succeed(0, 7);
    simulation::succeed(0, 9);

    assert_eq!(FRAMES.send_short(&[], 9), Err(SendError::NoData));
    let too_long = TooLong {
        length: 17,
        capacity: 16,
    };
    assert_eq!(
        FRAMES.send_short(&[&[1; 16]], 9),
        Err(SendError::TooLong(too_long))
    );
    FRAMES.send(&[&[1; 16]]).unwrap();
    call_queued();
    assert_eq!(simulation::sent(0), [1; 16]);
    simulation::finish();
}

#[test]
fn handles_that_a_driver_keeps() {
    simulation::load(__driver_module_enter, 1);
    check_kept_handles(Way::Keep);
    check_kept_handles(Way::KeepMailbox);
    check_endpoint_of_another_device();
    check_short_packets();
}
