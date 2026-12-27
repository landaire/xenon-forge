//! Timers expire once for each start, never early, and never after they were
//! stopped or their device went, also when the kernel had decided to call.

mod simulation;

use std::cell::Cell;
use std::time::Duration;

use simulation::GAMEPAD;
use simulation::choose;
use simulation::choose_next;
use xbox360_driver::Failure;
use xbox360_driver::usb;
use xbox360_driver::usb::Connection;
use xbox360_driver::usb::DeviceDescriptor;
use xbox360_driver::usb::In;
use xbox360_driver::usb::Input;
use xbox360_driver::usb::InterfaceDescriptor;
use xbox360_driver::usb::Limits;
use xbox360_driver::usb::Offer;
use xbox360_driver::usb::Timer;
use xbox360_driver::usb::TimerId;
use xbox360_driver::usb::Transfer;
use xbox360_driver::usb::TransferType;

const SHORT: Duration = Duration::from_millis(5);
const LONG: Duration = Duration::from_millis(8);

struct Blinker;

/// A timer, and when it must expire.
struct Tracked {
    timer: Timer<Blinker>,
    due: Option<u64>,
}

impl Tracked {
    fn new(timer: Option<Timer<Blinker>>) -> Self {
        let timer = timer.expect("a free timer");
        assert!(!timer.is_running());

        Self { timer, due: None }
    }

    fn start(&mut self, after: Duration) {
        self.timer.start(after);
        self.due = Some(simulation::time() + after.as_nanos() as u64 / 100);
        assert!(self.timer.is_running());
    }

    fn stop(&mut self) {
        self.timer.stop();
        self.due = None;
        assert!(!self.timer.is_running());
    }
}

struct Device {
    input: Input<Blinker>,
    timers: [Option<Tracked>; 2],
}

thread_local! {
    static EXPIRED: Cell<usize> = const { Cell::new(0) };
}

impl usb::Driver for Blinker {
    const LIMITS: Limits = Limits {
        devices: 2,
        endpoints: 1,
        transfers: 1,
        transfer_size: 8,
        timers: 2,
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
        let mut first = Tracked::new(offer.timer());
        let mut second = Tracked::new(offer.timer());
        assert!(offer.timer().is_none());
        assert_ne!(first.timer.id(), second.timer.id());
        first.start(SHORT);
        second.start(LONG);

        let descriptor = offer.endpoint::<In>(TransferType::Interrupt, 0).unwrap();
        // A device that is refused drops its timers while they run.
        let Ok(input) = offer.open(descriptor) else {
            return;
        };
        input.read_packet(offer.transfer().unwrap());
        offer.accept(Device {
            input,
            timers: [Some(first), Some(second)],
        });
    }

    fn completed(
        &mut self,
        device: &mut Connection<'_, Self>,
        transfer: Transfer<Self>,
        _result: Result<(), Failure>,
    ) {
        match choose(5) {
            0 => {}
            1 => {
                if let Some(timer) = &mut device.timers[1] {
                    timer.stop();
                }
            }
            2 => {
                if let Some(timer) = &mut device.timers[1] {
                    timer.start(LONG);
                }
            }
            3 => device.timers[1] = None,
            _ => {
                device.timers[1] = None;
                let mut timer = Tracked::new(device.timer());
                timer.start(SHORT);
                device.timers[1] = Some(timer);
            }
        }
        device.input.reset();
        device.input.read_packet(transfer);
    }

    fn expired(&mut self, device: &mut Connection<'_, Self>, id: TimerId) {
        EXPIRED.set(EXPIRED.get() + 1);
        let index = device
            .timers
            .iter()
            .position(|timer| timer.as_ref().is_some_and(|timer| timer.timer.id() == id))
            .expect("a timer that was dropped expires");
        let timer = device.timers[index].as_mut().unwrap();
        let due = timer.due.take().expect("a stopped timer expires");
        assert!(due <= simulation::time(), "a timer expires early");
        assert!(!timer.timer.is_running());

        match choose(3) {
            0 => {}
            1 => timer.start(SHORT),
            _ => {
                if let Some(other) = &mut device.timers[1 - index] {
                    other.stop();
                }
            }
        }
    }
}

usb::driver!(Blinker);
xbox360_driver::module!(Blinker);

fn expired_since(work: impl FnOnce()) -> usize {
    let before = EXPIRED.get();
    work();

    EXPIRED.get() - before
}

#[test]
fn timers_expire_as_they_were_started() {
    simulation::load(__driver_module_enter, 1);

    // Both are due, and the first stops the second.
    simulation::plug_in(0, &[GAMEPAD]);
    assert_eq!(simulation::set_timers(), 2);
    simulation::expire_later(1);
    choose_next(2);
    assert_eq!(expired_since(|| simulation::expire(0)), 1);
    assert_eq!(expired_since(|| simulation::call_due(0)), 0);
    simulation::finish();

    // A call that was decided before the second start is not for that one.
    simulation::plug_in(0, &[GAMEPAD]);
    simulation::expire_later(1);
    choose_next(2);
    simulation::succeed(0, 8);
    assert_eq!(expired_since(|| simulation::call_due(0)), 0);
    assert_eq!(simulation::set_timers(), 2);
    assert_eq!(expired_since(|| simulation::expire(1)), 1);
    simulation::finish();

    // While the kernel closes the endpoint of a removed device, its timers
    // still run, but the driver hears nothing.
    simulation::plug_in(0, &[GAMEPAD]);
    simulation::unplug(0);
    assert_eq!(simulation::set_timers(), 2);
    assert_eq!(expired_since(|| simulation::expire(0)), 0);
    simulation::finish();

    // Nor for the next device in the same place.
    simulation::plug_in(0, &[GAMEPAD]);
    simulation::expire_later(0);
    simulation::unplug(0);
    simulation::end_all_closes();
    simulation::plug_in(0, &[GAMEPAD]);
    assert_eq!(expired_since(|| simulation::call_due(0)), 0);
    assert_eq!(expired_since(|| simulation::expire(0)), 1);
    simulation::finish();

    let steps = simulation::steps(if cfg!(miri) { 2 } else { 4 });
    let sequences = simulation::run_sequences(steps, || {});
    println!("{sequences} sequences of {steps} steps");
}
