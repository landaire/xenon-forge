//! What other threads give a device: messages through a mailbox, and data
//! through an outlet. Everything that was accepted comes once and in its
//! order, or its device is gone, and nothing comes to the next device.

mod simulation;

use std::cell::Cell;
use std::cell::RefCell;
use std::sync::atomic::AtomicIsize;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;

use simulation::GAMEPAD;
use simulation::choose;
use simulation::choose_next;
use xbox360_driver::Failure;
use xbox360_driver::module::Module;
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

const ROOM: usize = 3;
const FRAMES_WAITING: usize = 2;

struct Adapter;

struct Device {
    /// `None` for a device that came while another had it open.
    commands: Option<OpenMailbox<Adapter, Command, ROOM>>,
    frames: Option<OpenOutlet<Adapter, FRAMES_WAITING>>,
    /// For the transfers of the driver itself.
    _output: Option<Output<Adapter>>,
    generation: usize,
}

/// Counted, to see that each one is dropped once.
#[derive(Debug, PartialEq)]
struct Command {
    number: usize,
    /// Of the device that had the mailbox open.
    generation: usize,
}

/// Of a message that can come to any device.
const ANY: usize = usize::MAX;
/// The number of a message that the driver sends to itself.
const OWN: usize = 0;

static COMMANDS: AtomicIsize = AtomicIsize::new(0);
/// The device that has the mailbox open.
static GENERATION: AtomicUsize = AtomicUsize::new(0);

impl Command {
    fn new(number: usize) -> Self {
        COMMANDS.fetch_add(1, Ordering::Relaxed);

        Self {
            number,
            generation: GENERATION.load(Ordering::Relaxed),
        }
    }
}

impl Drop for Command {
    fn drop(&mut self) {
        COMMANDS.fetch_sub(1, Ordering::Relaxed);
    }
}

usb::mailbox! {
    static REMOTE: Mailbox<Adapter, Command, ROOM>;
}
usb::outlet! {
    static FRAMES: Outlet<Adapter, FRAMES_WAITING>;
}

thread_local! {
    static RECEIVED: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    static FAILED: Cell<usize> = const { Cell::new(0) };
    static CHOOSES: Cell<bool> = const { Cell::new(false) };
    /// The driver opens the outlet, closes it, and sends by itself.
    static SENDS_ITSELF: Cell<bool> = const { Cell::new(false) };
    static COMPLETED: Cell<usize> = const { Cell::new(0) };
    /// How many transfers were free when the driver had closed the outlet.
    static FREE: Cell<usize> = const { Cell::new(0) };
}

impl usb::Driver for Adapter {
    const LIMITS: Limits = Limits::new(2)
        .with_endpoints(2)
        .with_transfers(3)
        .with_transfer_size(8);

    type Device = Device;

    fn load(_module: Module) -> Result<Self, Failure> {
        Ok(Self)
    }

    fn supports(
        &mut self,
        _device: &DeviceDescriptor,
        interface: Option<&InterfaceDescriptor>,
    ) -> bool {
        // The keyboard has no output.
        interface.is_some_and(|interface| interface.protocol() != usb::ProtocolCode::KEYBOARD)
    }

    fn add(&mut self, offer: Offer<'_, Self>) {
        let descriptor = offer.endpoint::<Out>(TransferType::Interrupt, 0).unwrap();
        let Ok(output) = offer.open(descriptor) else {
            return;
        };

        // With one transfer left there are not enough.
        let kept = [offer.transfer().unwrap(), offer.transfer().unwrap()];
        let refused = offer.outlet(&FRAMES, output).unwrap_err();
        let expected = [
            OutletReason::NoFreeTransfers {
                needed: FRAMES_WAITING,
            },
            OutletReason::InUse,
        ];
        assert!(expected.contains(&refused.reason));
        drop(kept);

        let mut frames = offer.outlet(&FRAMES, refused.output).ok();
        let mut own_output = None;
        if SENDS_ITSELF.get() {
            frames = None;
            let output = offer.open(descriptor).unwrap();
            for _ in 0..Self::LIMITS.transfers {
                let mut transfer = offer.transfer().unwrap();
                transfer.fill(&[1]).unwrap();
                output.write(transfer).unwrap();
            }
            own_output = Some(output);
        }
        let commands = offer.mailbox(&REMOTE);
        if commands.is_some() {
            assert!(offer.mailbox(&REMOTE).is_none());
            GENERATION.fetch_add(1, Ordering::Relaxed);
        }
        offer.accept(Device {
            commands,
            frames,
            _output: own_output,
            generation: GENERATION.load(Ordering::Relaxed),
        });
    }

    fn completed(
        &mut self,
        _device: &mut Connection<'_, Self>,
        _transfer: Transfer<Self>,
        _result: Result<(), Failure>,
    ) {
        assert!(SENDS_ITSELF.get(), "a transfer of the outlet");
        COMPLETED.set(COMPLETED.get() + 1);
    }
}

impl Receiver<Command> for Adapter {
    fn received(&mut self, device: &mut Connection<'_, Self>, message: Command) {
        assert!(device.commands.is_some(), "a message for another device");
        assert!([ANY, device.generation].contains(&message.generation));
        if message.number == OWN {
            return;
        }
        RECEIVED.with_borrow_mut(|received| received.push(message.number));

        if CHOOSES.get() {
            match choose(4) {
                0 => {}
                1 => device.commands = None,
                2 => device.frames = None,
                _ => {
                    // It waits for the next call.
                    let _ = REMOTE.post(Command::new(OWN));
                }
            }
        }
    }
}

impl Sender for Adapter {
    fn send_failed(&mut self, device: &mut Connection<'_, Self>, _failure: Failure) {
        FAILED.set(FAILED.get() + 1);
        if choose(2) == 0 {
            device.frames.as_ref().unwrap().output().reset();
        } else {
            device.frames = None;
            let free: Vec<_> = std::iter::from_fn(|| device.transfer()).collect();
            FREE.set(free.len());
        }
    }
}

usb::driver!(Adapter);
xbox360_driver::module!(Adapter);

fn received() -> Vec<usize> {
    RECEIVED.take()
}

fn check_messages() {
    assert_eq!(
        REMOTE.post(Command::new(0)).unwrap_err(),
        PostError::Closed(Command::new(0))
    );

    simulation::plug_in(0, &[GAMEPAD]);
    REMOTE.post(Command::new(1)).unwrap();
    REMOTE.post(Command::new(2)).unwrap();
    REMOTE.post(Command::new(3)).unwrap();
    let full = REMOTE.post(Command::new(9)).unwrap_err();
    assert_eq!(full.into_message().number, 9);
    assert_eq!(simulation::queued(), 1);
    simulation::call_queued();
    assert_eq!(received(), [1, 2, 3]);

    // What waits when the device goes is dropped, also for the next one.
    REMOTE.post(Command::new(4)).unwrap();
    simulation::unplug(0);
    simulation::end_all_closes();
    assert!(matches!(
        REMOTE.post(Command::new(5)),
        Err(PostError::Closed(_))
    ));
    simulation::plug_in(1, &[GAMEPAD]);
    REMOTE.post(Command::new(6)).unwrap();
    simulation::call_queued();
    assert_eq!(received(), [6]);
    simulation::finish();
    assert_eq!(COMMANDS.load(Ordering::Relaxed), 0);
}

fn check_frames() {
    assert_eq!(FRAMES.send(&[&[1]]), Err(SendError::Closed));
    simulation::plug_in(0, &[GAMEPAD]);
    assert_eq!(FRAMES.send(&[]), Err(SendError::NoData));
    assert_eq!(FRAMES.send(&[&[], &[]]), Err(SendError::NoData));
    let too_long = TooLong {
        length: 9,
        capacity: 8,
    };
    assert_eq!(
        FRAMES.send(&[&[0; 8], &[0]]),
        Err(SendError::TooLong(too_long))
    );

    FRAMES.send(&[&[1, 2, 3], &[4]]).unwrap();
    FRAMES.send(&[&[5; 8]]).unwrap();
    assert_eq!(FRAMES.send(&[&[6]]), Err(SendError::Full));
    simulation::call_queued();
    assert_eq!(simulation::sent(0), [1, 2, 3, 4]);
    assert_eq!(simulation::sent(1), [5; 8]);

    // The place of a frame is free when the device has it.
    assert_eq!(FRAMES.send(&[&[6]]), Err(SendError::Full));
    simulation::succeed(0, 4);
    FRAMES.send(&[&[7]]).unwrap();
    simulation::call_queued();
    assert_eq!(simulation::sent(1), [7]);

    // The driver hears of a failure, and can go on.
    simulation::fail_transfer(0, 0);
    assert_eq!(FAILED.get(), 1);
    simulation::succeed(0, 1);
    FRAMES.send(&[&[8]]).unwrap();
    simulation::call_queued();
    assert_eq!(simulation::sent(0), [8]);

    // Or it closes the outlet. What runs is cancelled, and belongs to the
    // kernel until then.
    FRAMES.send(&[&[9]]).unwrap();
    simulation::call_queued();
    assert_eq!(simulation::running(), 2);
    choose_next(1);
    simulation::fail_transfer(0, 0);
    assert_eq!(FREE.get(), 2);
    assert_eq!(FRAMES.send(&[&[10]]), Err(SendError::Closed));
    simulation::finish();

    // The next device can open it, and what waits when it goes is not sent.
    simulation::plug_in(0, &[GAMEPAD]);
    FRAMES.send(&[&[11]]).unwrap();
    simulation::unplug(0);
    simulation::call_queued();
    assert_eq!(simulation::running(), 0);
    simulation::finish();
    simulation::plug_in(0, &[GAMEPAD]);
    FRAMES.send(&[&[12]]).unwrap();
    simulation::finish();

    // The transfers are the driver's again after the outlet.
    SENDS_ITSELF.set(true);
    simulation::plug_in(0, &[GAMEPAD]);
    for _ in 0..3 {
        simulation::succeed(0, 1);
    }
    assert_eq!(COMPLETED.get(), 3);
    simulation::finish();
    SENDS_ITSELF.set(false);
}

/// Other threads post and send while the device comes and goes. Miri looks
/// for data races.
fn check_threads() {
    let rounds = if cfg!(miri) { 3 } else { 2000 };
    let is_done = AtomicUsize::new(0);

    std::thread::scope(|scope| {
        for first in [100, 200] {
            let is_done = &is_done;
            scope.spawn(move || {
                let mut number = first;
                while is_done.load(Ordering::Relaxed) == 0 {
                    let mut command = Command::new(number);
                    command.generation = ANY;
                    let _ = REMOTE.post(command);
                    let _ = FRAMES.send(&[&[number as u8; 3]]);
                    number += 1;
                    std::thread::yield_now();
                }
            });
        }

        for _ in 0..rounds {
            simulation::plug_in(0, &[GAMEPAD]);
            for _ in 0..3 {
                if simulation::queued() != 0 {
                    simulation::call_queued();
                }
                if simulation::running() != 0 {
                    let frame = simulation::sent(0);
                    assert!(frame.iter().all(|&byte| byte == frame[0]));
                    simulation::succeed(0, 3);
                }
            }
            simulation::finish();
        }
        is_done.store(1, Ordering::Relaxed);
    });
    while simulation::queued() != 0 {
        simulation::call_queued();
    }
    assert_eq!(COMMANDS.load(Ordering::Relaxed), 0);
}

#[test]
fn what_other_threads_give_a_device() {
    simulation::load(__driver_module_enter, 1);
    check_messages();
    check_frames();
    check_threads();

    CHOOSES.set(true);
    received();
    let next = Cell::new(0);
    let steps = simulation::steps(if cfg!(miri) { 2 } else { 5 });
    let sequences = simulation::run_sequences_with(
        steps,
        2,
        |request| {
            next.set(next.get() + 1);
            if request == 0 {
                let _ = REMOTE.post(Command::new(next.get()));
            } else {
                let _ = FRAMES.send(&[&[next.get() as u8; 5]]);
            }
        },
        || {
            assert!(received().is_sorted(), "messages change their order");
            assert_eq!(COMMANDS.load(Ordering::Relaxed), 0);
            next.set(0);
        },
    );
    println!("{sequences} sequences of {steps} steps");
}
