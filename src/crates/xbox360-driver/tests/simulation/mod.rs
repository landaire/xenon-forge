//! A simulation of the kernel's USB functions, which makes the calls of the
//! kernel in every order and checks each call of the driver.
//!
//! The order is that of the kernel: it asks the drivers for one interface
//! after the other, and the one that claims it must answer before `AddDevice`
//! returns. A transfer may end at any time until the close of its endpoint
//! does. Those that did not end by then are cancelled just before. No function
//! calls a driver back before it returns.
//!
//! What the kernel frees is freed here too, and physical memory starts
//! without a value, so that Miri finds each use after the end and each read
//! of bytes that nobody wrote:
//!
//! ```text
//! cargo +nightly miri test -p xbox360-driver --test '*'
//! ```
//!
//! `SIMULATION_STEPS` sets the length of the sequences. Miri passes it on with
//! `MIRIFLAGS=-Zmiri-env-forward=SIMULATION_STEPS`.

// Each test uses a part of it.
#![allow(dead_code)]

use std::alloc::Layout;
use std::cell::Cell;
use std::cell::RefCell;
use std::ffi::CStr;
use std::ffi::c_char;
use std::ffi::c_void;
use std::fmt::Display;
use std::mem::MaybeUninit;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering;

use xbox360_driver::sys::status::NtStatus;
use xbox360_driver::sys::xboxkrnl::Boolean;
use xbox360_driver::sys::xboxkrnl::Boolean8;
use xbox360_driver::sys::xboxkrnl::Handle;
use xbox360_driver::sys::xboxkrnl::Irql;
use xbox360_driver::sys::xboxkrnl::Kdpc;
use xbox360_driver::sys::xboxkrnl::KspinLock;
use xbox360_driver::sys::xboxkrnl::Ktimer;
use xbox360_driver::sys::xboxkrnl::MemoryRegion;
use xbox360_driver::sys::xboxkrnl::PageProtection;
use xbox360_driver::sys::xboxkrnl::ProcessType;
use xbox360_driver::sys::xboxkrnl::ThreadCreationFlags;
use xbox360_driver::sys::xboxkrnl::TimerType;
use xbox360_driver::thread::StartRoutine;
use xbox360_driver::usb::DeviceDescriptor;
use xbox360_driver::usb::LittleEndian16;
use xbox360_driver::usb::raw::AsyncRequest;
use xbox360_driver::usb::raw::AsyncTransfer;
use xbox360_driver::usb::raw::ControlTransfer;
use xbox360_driver::usb::raw::DeferredRoutine;
use xbox360_driver::usb::raw::DeviceNode;
use xbox360_driver::usb::raw::DriverObject;
use xbox360_driver::usb::raw::EndpointHandle;
use xbox360_driver::usb::raw::RawEndpointDescriptor;

const SUCCESS: NtStatus = NtStatus(0);
const UNSUCCESSFUL: NtStatus = NtStatus(0xc000_0001);
const INSUFFICIENT_RESOURCES: NtStatus = NtStatus(0xc000_009a);
const CANCELLED: NtStatus = NtStatus(0xc000_0120);

const BULK: u8 = 2;
const INTERRUPT: u8 = 3;
const DEVICE_TO_HOST: u8 = 0x80;

/// The most bytes of a request on a high-speed controller, from the begin of
/// the page in which its buffer starts.
const REQUEST_END: usize = 0x5000;
const PAGE_OFFSET: usize = 0xfff;

/// The entry point that `module!` defines.
pub type Enter = unsafe extern "C" fn(u32, u32, u32) -> Boolean;

/// An interface of a simulated device.
#[derive(Clone, Copy)]
pub struct Interface {
    pub class: u8,
    pub protocol: u8,
    pub endpoints: &'static [DeviceEndpoint],
}

/// An endpoint of a simulated device.
#[derive(Clone, Copy)]
pub struct DeviceEndpoint {
    pub address: u8,
    /// `bmAttributes`: the transfer type.
    pub attributes: u8,
    pub packet_size: u16,
    pub interval: u8,
}

pub const fn interrupt(address: u8, packet_size: u16) -> DeviceEndpoint {
    DeviceEndpoint {
        address,
        attributes: INTERRUPT,
        packet_size,
        interval: 4,
    }
}

pub const fn bulk(address: u8, packet_size: u16) -> DeviceEndpoint {
    DeviceEndpoint {
        address,
        attributes: BULK,
        packet_size,
        interval: 0,
    }
}

pub const GAMEPAD: Interface = Interface {
    class: 3,
    protocol: 0,
    endpoints: &[interrupt(0x81, 8), interrupt(0x02, 8)],
};
pub const SECOND_GAMEPAD: Interface = Interface {
    class: 3,
    protocol: 0,
    endpoints: &[interrupt(0x83, 8), interrupt(0x04, 8)],
};
pub const KEYBOARD: Interface = Interface {
    class: 3,
    protocol: 1,
    endpoints: &[interrupt(0x82, 8)],
};

/// The bytes that every device sends.
pub const REPORT: [u8; 8] = [0x80, 0x80, 0x80, 0x80, 0x08, 0x00, 0x11, 0x22];

/// Memory of the kernel that the driver has the address of. It is freed when
/// the kernel is done with it.
struct Owned<T>(NonNull<T>);

impl<T> Owned<T> {
    fn new(value: T) -> Self {
        let memory = Box::into_raw(Box::new(value));

        Self(NonNull::new(memory).expect("a box has an address"))
    }

    fn address(&self) -> NonNull<T> {
        self.0
    }
}

impl<T> Drop for Owned<T> {
    fn drop(&mut self) {
        // SAFETY: `new` got the memory from a box, which nothing else owns.
        drop(unsafe { Box::from_raw(self.0.as_ptr()) });
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// `AddDevice` runs.
    Offered,
    /// The driver has accepted it.
    Served,
    /// `RemoveDevice` was called.
    Removing,
}

/// Tells the nodes apart that had the same memory one after the other.
#[derive(Clone, Copy, PartialEq, Eq)]
struct NodeId(usize);

/// An interface that the driver was offered, until it refuses it or gives it
/// back.
struct Node {
    id: NodeId,
    driver: NonNull<DriverObject>,
    memory: Owned<DeviceNode>,
    /// Gone after the answer.
    device_descriptor: Option<Owned<[u8; 18]>>,
    endpoint_descriptors: Vec<Owned<RawEndpointDescriptor>>,

    endpoints: &'static [DeviceEndpoint],
    default: Rc<Owned<u64>>,
    port: usize,
    phase: Phase,
    plugged: bool,
}

impl Node {
    fn address(&self) -> NonNull<DeviceNode> {
        self.memory.address()
    }

    fn default_endpoint(&self) -> EndpointHandle {
        self.default.address().cast()
    }
}

struct Endpoint {
    memory: Owned<u64>,
    node: NodeId,
    address: u8,
    /// A transfer failed, and the driver did not reset the endpoint.
    halted: bool,
}

impl Endpoint {
    fn handle(&self) -> EndpointHandle {
        self.memory.address().cast()
    }
}

/// The fields of a request, which the driver may not change while the kernel
/// has it.
#[derive(Clone, Copy, PartialEq)]
struct Fields {
    context: usize,
    routine: usize,
    endpoint: Option<EndpointHandle>,
    buffer: Option<NonNull<u8>>,
    length: u32,
    allow_short: bool,
}

/// A transfer that the driver started.
#[derive(Clone, Copy)]
struct Run {
    transfer: NonNull<AsyncTransfer>,
    fields: Fields,
    node: NodeId,
    /// The controller writes to the buffer.
    input: bool,
}

/// A close request of the driver.
#[derive(Clone, Copy)]
struct Close {
    request: NonNull<AsyncRequest>,
    fields: Fields,
    node: NodeId,
    /// Only the transfers of the node end, not the endpoint.
    default: bool,
}

/// A timer that is set.
#[derive(Clone, Copy)]
struct SetTimer {
    timer: *mut Ktimer,
    call: NonNull<Kdpc>,
    due: u64,
}

/// What the driver gave `KeInitializeDpc`.
#[derive(Clone, Copy)]
struct DeferredCall {
    call: *mut Kdpc,
    routine: DeferredRoutine,
    context: *mut c_void,
}

/// What happened in a sequence, for the message of a failure.
#[derive(Debug)]
#[expect(dead_code, reason = "the fields are only printed")]
enum Event {
    NotClaimed { port: usize, number: usize },
    Offered { port: usize, number: usize },
    Served,
    Refused,
    TransferEnds { index: usize, length: usize },
    TransferFails { index: usize, length: usize },
    CloseEnds { index: usize },
    TimerExpires { index: usize },
    TimerIsDue { index: usize },
    TimerIsCalled { index: usize },
    QueuedCall,
    Asked { number: usize },
    AllClosesEnd,
    Unplugged { port: usize },
    RemovedAgain { port: usize },
    GivenBack,
}

#[derive(Default)]
struct Kernel {
    /// In the order of their registration, in which the kernel asks them.
    drivers: Vec<NonNull<DriverObject>>,
    memory: Vec<(NonNull<u8>, Layout)>,
    /// How many allocations there is physical memory for.
    allocations_left: usize,
    /// How many of the next endpoints cannot be opened.
    failures: usize,

    nodes: Vec<Node>,
    nodes_so_far: usize,
    endpoints: Vec<Endpoint>,
    runs: Vec<Run>,
    closes: Vec<Close>,

    /// `KeQueryInterruptTime`.
    time: u64,
    calls: Vec<DeferredCall>,
    initialized_timers: Vec<*mut Ktimer>,
    timers: Vec<SetTimer>,
    /// The kernel took these timers off its list, and will call their
    /// routines whatever the driver does until then.
    due_calls: Vec<NonNull<Kdpc>>,

    /// The threads that a module has started, and the handles that it holds.
    threads: Vec<(StartRoutine, ThreadCreationFlags)>,
    open_handles: usize,
    no_threads: bool,

    in_driver: bool,
    answers: usize,
    events: Vec<Event>,
    output: String,
}

/// The numbers of a sequence, and how many there are at each place.
#[derive(Default)]
struct Choices {
    chosen: Vec<Choice>,
    place: usize,
    exploring: bool,
    /// The next number outside the sequences.
    next: usize,
}

struct Choice {
    chosen: usize,
    count: usize,
}

/// The queue of deferred calls that other threads of the test can use too.
static QUEUED: Mutex<Vec<QueuedCall>> = Mutex::new(Vec::new());

struct QueuedCall(NonNull<Kdpc>);

// SAFETY: the kernel's threads share the calls that are queued.
unsafe impl Send for QueuedCall {}

thread_local! {
    static KERNEL: RefCell<Kernel> = RefCell::default();
    static CHOICES: RefCell<Choices> = RefCell::default();
}

fn with<R>(work: impl FnOnce(&mut Kernel) -> R) -> R {
    KERNEL.with_borrow_mut(work)
}

impl Kernel {
    /// Ends the test. The driver calls through `extern "C"`, which a panic
    /// cannot leave.
    fn fail(&self, message: impl Display) -> ! {
        eprintln!("{message}\nafter");
        for event in &self.events {
            eprintln!("    {event:?}");
        }

        std::process::abort();
    }

    fn check(&self, condition: bool, message: impl Display) {
        if !condition {
            self.fail(message);
        }
    }

    fn event(&mut self, event: Event) {
        self.events.push(event);
    }

    /// The node of a call of the driver.
    fn node(&self, address: NonNull<DeviceNode>, call: &str) -> &Node {
        self.check(
            self.in_driver,
            format_args!("{call} outside the routines of the driver"),
        );

        match self.nodes.iter().find(|node| node.address() == address) {
            Some(node) => node,
            None => self.fail(format_args!("{call} for a device that the kernel has back")),
        }
    }

    /// An endpoint of a call of the driver, which must be open.
    fn endpoint(&mut self, handle: Option<EndpointHandle>, call: &str) -> &mut Endpoint {
        let closing = self
            .closes
            .iter()
            .any(|close| close.fields.endpoint == handle);
        self.check(
            !closing,
            format_args!("{call} on an endpoint that is closing"),
        );

        match self
            .endpoints
            .iter()
            .position(|endpoint| Some(endpoint.handle()) == handle)
        {
            Some(index) => &mut self.endpoints[index],
            None => self.fail(format_args!("{call} on an endpoint that is not open")),
        }
    }

    fn is_plugged(&self, port: usize) -> bool {
        self.nodes
            .iter()
            .any(|node| node.port == port && node.plugged)
    }

    fn is_halted(&self, run: &Run) -> bool {
        self.endpoints
            .iter()
            .any(|endpoint| Some(endpoint.handle()) == run.fields.endpoint && endpoint.halted)
    }

    fn queue_close(&mut self, node: NodeId, request: NonNull<AsyncRequest>, default: bool) {
        // SAFETY: the driver keeps the request in place.
        let fields = unsafe { close_fields(request) };
        self.check(fields.routine != 0, "a close without a completion routine");
        self.check(
            self.closes.iter().all(|close| close.request != request),
            "a close request is used twice",
        );

        self.closes.push(Close {
            request,
            fields,
            node,
            default,
        });
    }
}

/// # Safety
///
/// The transfer is live.
unsafe fn transfer_fields(transfer: NonNull<AsyncTransfer>) -> Fields {
    // SAFETY: by the caller.
    let transfer = unsafe { transfer.as_ref() };

    Fields {
        context: transfer.context.addr(),
        routine: transfer.routine.map_or(0, |routine| routine as usize),
        endpoint: transfer.endpoint,
        buffer: transfer.buffer,
        length: transfer.length,
        allow_short: transfer.allow_short,
    }
}

/// # Safety
///
/// The request is live.
unsafe fn close_fields(request: NonNull<AsyncRequest>) -> Fields {
    // SAFETY: by the caller.
    let request = unsafe { request.as_ref() };

    Fields {
        context: request.context.addr(),
        routine: request.routine.map_or(0, |routine| routine as usize),
        endpoint: request.endpoint,
        buffer: None,
        length: 0,
        allow_short: false,
    }
}

/// Runs a routine of the driver, while the simulation has no borrow.
fn call_driver<R>(routine: impl FnOnce() -> R) -> R {
    with(|kernel| kernel.in_driver = true);
    let result = routine();
    with(|kernel| kernel.in_driver = false);

    result
}

/// A number below `count`. The simulation runs a sequence once for every
/// number, so a driver that asks here what to do is tested with each of its
/// answers. Outside the sequences it is 0, or once that of [`choose_next`].
pub fn choose(count: usize) -> usize {
    CHOICES.with_borrow_mut(|choices| {
        if !choices.exploring {
            return std::mem::take(&mut choices.next);
        }

        if choices.place == choices.chosen.len() {
            choices.chosen.push(Choice { chosen: 0, count });
        }
        let choice = &choices.chosen[choices.place];
        assert_eq!(choice.count, count, "the sequence does not repeat");
        choices.place += 1;

        choice.chosen
    })
}

/// Outside the sequences, the next [`choose`] returns `next`.
pub fn choose_next(next: usize) {
    CHOICES.with_borrow_mut(|choices| choices.next = next);
}

/// Offers the interfaces of a device one after the other.
pub fn plug_in(port: usize, interfaces: &[Interface]) {
    let default = Rc::new(Owned::new(0_u64));
    let drivers = with(|kernel| kernel.drivers.clone());

    for (number, interface) in interfaces.iter().enumerate() {
        let device_descriptor = Owned::new([
            0x12, 1, 0x00, 0x02, 0, 0, 0, 8, 0x09, 0x12, 0x01, 0x00, 0, 0, 0, 0, 0, 1,
        ]);
        let interface_descriptor = Owned::new([
            9,
            4,
            number as u8,
            0,
            interface.endpoints.len() as u8,
            interface.class,
            0,
            interface.protocol,
            0,
        ]);

        let claiming = drivers.iter().copied().find(|object| {
            // SAFETY: the driver filled the object before the registration.
            // The descriptors are live, and no other routine runs.
            call_driver(|| unsafe {
                let supports = object.as_ref().supports_device.expect("SupportsDevice");
                supports(
                    Some(interface_descriptor.address().cast()),
                    device_descriptor.address().cast(),
                    object.as_ptr(),
                )
            })
            .get()
        });
        let Some(driver) = claiming else {
            with(|kernel| kernel.event(Event::NotClaimed { port, number }));
            continue;
        };

        let node = Node {
            id: with(|kernel| {
                kernel.nodes_so_far += 1;
                NodeId(kernel.nodes_so_far)
            }),
            driver,
            // SAFETY: zeros are a null pointer and whole numbers.
            memory: Owned::new(unsafe { MaybeUninit::<DeviceNode>::zeroed().assume_init() }),
            device_descriptor: Some(device_descriptor),
            endpoint_descriptors: interface
                .endpoints
                .iter()
                .map(|endpoint| {
                    Owned::new(RawEndpointDescriptor {
                        length: 7,
                        descriptor_type: 5,
                        address: endpoint.address,
                        attributes: endpoint.attributes,
                        max_packet_size: LittleEndian16::new(endpoint.packet_size),
                        interval: endpoint.interval,
                    })
                })
                .collect(),

            endpoints: interface.endpoints,
            default: Rc::clone(&default),
            port,
            phase: Phase::Offered,
            plugged: true,
        };
        let address = node.address();
        with(|kernel| {
            kernel.event(Event::Offered { port, number });
            kernel.nodes.push(node);
            kernel.answers = 0;
        });

        // SAFETY: as above, and the node waits for the answer.
        call_driver(|| unsafe {
            let add = driver.as_ref().add_device.expect("AddDevice");
            add(address);
        });
        with(|kernel| {
            kernel.check(
                kernel.answers == 1,
                format_args!("AddDevice returned after {} answers", kernel.answers),
            );
        });
    }
}

pub fn is_plugged(port: usize) -> bool {
    with(|kernel| kernel.is_plugged(port))
}

/// The next endpoint cannot be opened.
pub fn plug_in_without_endpoint(port: usize, interfaces: &[Interface]) {
    with(|kernel| kernel.failures = 1);
    plug_in(port, interfaces);
    with(|kernel| kernel.failures = 0);
}

/// Pulls a device out: the kernel marks all its interfaces and then calls the
/// driver for each.
pub fn unplug(port: usize) {
    let removed: Vec<_> = with(|kernel| {
        kernel.event(Event::Unplugged { port });
        kernel
            .nodes
            .iter_mut()
            .filter(|node| node.port == port && node.phase == Phase::Served)
            .map(|node| {
                node.plugged = false;
                (node.driver, node.address())
            })
            .collect()
    });

    for (driver, address) in removed {
        with(|kernel| {
            for node in &mut kernel.nodes {
                if node.address() == address {
                    node.phase = Phase::Removing;
                }
            }
        });

        remove(driver, address);
    }
}

fn remove(driver: NonNull<DriverObject>, address: NonNull<DeviceNode>) {
    // SAFETY: the driver filled the object before the registration, and has
    // accepted the node. No other routine runs.
    call_driver(|| unsafe {
        let remove = driver.as_ref().remove_device.expect("RemoveDevice");
        remove(address);
    });
}

/// Removes the interfaces of a device again that the drivers did not give
/// back yet. The kernel does so when the driver of another interface answers
/// after the device was unplugged.
fn remove_again(port: usize) {
    let removed: Vec<_> = with(|kernel| {
        kernel.event(Event::RemovedAgain { port });
        kernel
            .nodes
            .iter()
            .filter(|node| node.port == port && node.phase == Phase::Removing)
            .map(|node| (node.driver, node.address()))
            .collect()
    });

    for (driver, address) in removed {
        remove(driver, address);
    }
}

pub fn time() -> u64 {
    with(|kernel| kernel.time)
}

pub fn set_timers() -> usize {
    with(|kernel| kernel.timers.len())
}

/// The timer `index` of those that are set expires, and its routine is called.
pub fn expire(index: usize) {
    with(|kernel| kernel.event(Event::TimerExpires { index }));
    let call = take_timer(index);
    call_deferred(call);
}

/// The timer `index` of those that are set expires, but the kernel calls the
/// routines of others first.
pub fn expire_later(index: usize) {
    with(|kernel| kernel.event(Event::TimerIsDue { index }));
    let call = take_timer(index);
    with(|kernel| kernel.due_calls.push(call));
}

/// Calls the routine `index` of those that [`expire_later`] left.
pub fn call_due(index: usize) {
    let call = with(|kernel| {
        kernel.event(Event::TimerIsCalled { index });
        kernel.due_calls.remove(index)
    });
    call_deferred(call);
}

pub fn queued() -> usize {
    QUEUED.lock().unwrap_or_else(PoisonError::into_inner).len()
}

/// Makes the oldest of the calls that were asked for.
pub fn call_queued() {
    with(|kernel| kernel.event(Event::QueuedCall));
    let call = QUEUED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(0);
    call_deferred(call.0);
}

fn take_timer(index: usize) -> NonNull<Kdpc> {
    with(|kernel| {
        let timer = kernel.timers.remove(index);
        kernel.time = kernel.time.max(timer.due);

        timer.call
    })
}

fn call_deferred(address: NonNull<Kdpc>) {
    const USB_THREAD: u8 = 2;

    let call = with(|kernel| {
        // SAFETY: the driver keeps its call in place. The byte is the target
        // of the call.
        let target = unsafe { address.cast::<u8>().add(3).read() };
        kernel.check(
            target == USB_THREAD + 1,
            "a deferred call beside the other routines",
        );
        *kernel
            .calls
            .iter()
            .find(|call| call.call == address.as_ptr())
            .expect("checked by KeSetTimerEx")
    });

    // SAFETY: the driver gave the kernel this routine for its call.
    call_driver(|| unsafe { (call.routine)(address, call.context, 0, 0) });
}

pub fn running() -> usize {
    with(|kernel| kernel.runs.len())
}

/// Ends the transfer `index` with a success after `length` bytes.
pub fn succeed(index: usize, length: usize) {
    with(|kernel| kernel.event(Event::TransferEnds { index, length }));
    end_run(index, SUCCESS, length, length);
}

/// Ends the transfer `index` after `length` bytes, but counts `counted`.
pub fn succeed_with_wrong_count(index: usize, length: usize, counted: usize) {
    end_run(index, SUCCESS, length, counted);
}

/// Ends the transfer `index` with an error of the device after `length` bytes.
pub fn fail_transfer(index: usize, length: usize) {
    with(|kernel| kernel.event(Event::TransferFails { index, length }));
    end_run(index, UNSUCCESSFUL, length, length);
}

/// The bytes that the transfer `index` sends.
pub fn sent(index: usize) -> Vec<u8> {
    with(|kernel| {
        let run = &kernel.runs[index];
        kernel.check(!run.input, "the transfer does not send");

        run.fields.buffer.map_or(Vec::new(), |buffer| {
            // SAFETY: `UsbdQueueAsyncTransfer` has read the same bytes, and the
            // driver does not write to them while the transfer runs.
            unsafe { std::slice::from_raw_parts(buffer.as_ptr(), run.fields.length as usize) }
                .to_vec()
        })
    })
}

/// The bytes that the transfer `index` asks for.
pub fn requested(index: usize) -> usize {
    with(|kernel| kernel.runs[index].fields.length as usize)
}

fn end_run(index: usize, status: NtStatus, length: usize, counted: usize) {
    let run = with(|kernel| {
        let run = kernel.runs.remove(index);

        // SAFETY: the driver keeps the transfer in place.
        let fields = unsafe { transfer_fields(run.transfer) };
        kernel.check(fields == run.fields, "a transfer was changed while it ran");

        if status == UNSUCCESSFUL {
            for endpoint in &mut kernel.endpoints {
                endpoint.halted |= Some(endpoint.handle()) == run.fields.endpoint;
            }
        }

        run
    });

    if let (true, Some(buffer)) = (run.input, run.fields.buffer) {
        for (offset, byte) in REPORT.iter().cycle().take(length).enumerate() {
            // SAFETY: `UsbdQueueAsyncTransfer` found the buffer in physical
            // memory, and the length is not above that of the transfer.
            unsafe { buffer.add(offset).write(*byte) };
        }
    }

    // SAFETY: the kernel gives the transfer back to its routine, and no other
    // routine runs.
    unsafe {
        (*run.transfer.as_ptr()).completed = counted as u32;
        let routine = (*run.transfer.as_ptr()).routine.expect("checked before");
        call_driver(|| routine(run.transfer, status));
    }
}

/// Ends the closes that the kernel finds together. Those of default endpoints
/// come first, each with its transfers. Then the transfers of all others end,
/// and then these closes, the last one first.
fn end_closes(closes: Vec<Close>) {
    let (defaults, others): (Vec<_>, Vec<_>) = closes.into_iter().partition(|close| close.default);

    for close in defaults {
        cancel_runs(&close);
        end_close(&close);
    }
    for close in &others {
        cancel_runs(close);
    }
    for close in others.iter().rev() {
        end_close(close);
    }
}

thread_local! {
    static IS_HIGH_SPEED: Cell<bool> = const { Cell::new(false) };
}

/// Whether transfers are cancelled as the kernel's driver of high-speed
/// controllers does it: with the count that they were queued with.
pub fn set_high_speed(is_high_speed: bool) {
    IS_HIGH_SPEED.set(is_high_speed);
}

/// Cancels the transfers on an endpoint that closes. A part of the data of the
/// first may have come.
fn cancel_runs(close: &Close) {
    let mut length = usize::from(!IS_HIGH_SPEED.get());

    while let Some(index) = with(|kernel| {
        kernel
            .runs
            .iter()
            .position(|run| run.fields.endpoint == close.fields.endpoint && run.node == close.node)
    }) {
        let length = std::mem::take(&mut length).min(requested(index));
        let counted = if length == 0 {
            with(|kernel| {
                let transfer = kernel.runs[index].transfer;
                // SAFETY: the driver keeps the transfer in place.
                unsafe { (*transfer.as_ptr()).completed as usize }
            })
        } else {
            length
        };
        end_run(index, CANCELLED, length, counted);
    }
}

fn end_close(close: &Close) {
    with(|kernel| {
        // SAFETY: the driver keeps the request in place.
        let fields = unsafe { close_fields(close.request) };
        kernel.check(
            fields == close.fields,
            "a close request was changed while the kernel had it",
        );

        kernel.closes.retain(|other| other.request != close.request);
        if !close.default {
            kernel
                .endpoints
                .retain(|endpoint| Some(endpoint.handle()) != close.fields.endpoint);
        }
    });

    // SAFETY: the kernel gives the request back to its routine, and no other
    // routine runs.
    unsafe {
        let routine = (*close.request.as_ptr()).routine.expect("checked before");
        call_driver(|| routine(close.request, SUCCESS));
    }
}

/// Lets the kernel end everything that is closing.
pub fn end_all_closes() {
    loop {
        let closes = with(|kernel| kernel.closes.clone());
        if closes.is_empty() {
            return;
        }

        end_closes(closes);
    }
}

/// Pulls all devices out and lets the kernel finish.
pub fn finish() {
    let ports: Vec<_> = with(|kernel| kernel.nodes.iter().map(|node| node.port).collect());
    for port in ports {
        if is_plugged(port) {
            unplug(port);
        }
    }
    end_all_closes();

    with(|kernel| {
        kernel.check(
            kernel.timers.is_empty(),
            "a timer runs after the end of its device",
        );
    });
    while with(|kernel| !kernel.due_calls.is_empty()) {
        call_due(0);
    }
    while queued() != 0 {
        call_queued();
    }

    with(|kernel| {
        kernel.check(
            kernel.runs.is_empty(),
            "a transfer runs without an endpoint",
        );
        kernel.check(kernel.endpoints.is_empty(), "an endpoint was never closed");
        kernel.check(
            kernel.nodes.is_empty(),
            "the kernel never got a removed device back",
        );
    });
}

/// A step that the kernel can make.
#[derive(Clone, Copy)]
enum Step {
    PlugIn(usize),
    PlugInTwo(usize),
    PlugInWithoutEndpoint(usize),
    Unplug(usize),
    RemoveAgain(usize),
    Succeed(usize, usize),
    Fail(usize, usize),
    EndClose(usize),
    EndAllCloses,
    Expire(usize),
    ExpireLater(usize),
    CallDue(usize),
    CallQueued,
    Ask(usize),
}

fn possible_steps(requests: usize) -> Vec<Step> {
    const PORTS: usize = 2;

    with(|kernel| {
        let mut steps = Vec::new();

        for port in 0..PORTS {
            if kernel.is_plugged(port) {
                steps.push(Step::Unplug(port));
            } else {
                steps.push(Step::PlugIn(port));
                steps.push(Step::PlugInTwo(port));
                steps.push(Step::PlugInWithoutEndpoint(port));
            }
            if kernel
                .nodes
                .iter()
                .any(|node| node.port == port && node.phase == Phase::Removing)
            {
                steps.push(Step::RemoveAgain(port));
            }
        }

        for (index, run) in kernel.runs.iter().enumerate() {
            if kernel.is_halted(run) {
                continue;
            }

            let length = run.fields.length as usize;
            steps.push(Step::Succeed(index, length));
            steps.push(Step::Fail(index, length / 2));
            if run.fields.allow_short && length != 0 {
                steps.push(Step::Succeed(index, length - 1));
            }
        }

        for index in 0..kernel.closes.len() {
            steps.push(Step::EndClose(index));
        }
        if kernel.closes.len() > 1 {
            steps.push(Step::EndAllCloses);
        }

        for index in 0..kernel.timers.len() {
            steps.push(Step::Expire(index));
            steps.push(Step::ExpireLater(index));
        }
        for index in 0..kernel.due_calls.len() {
            steps.push(Step::CallDue(index));
        }

        if queued() != 0 {
            steps.push(Step::CallQueued);
        }
        for number in 0..requests {
            steps.push(Step::Ask(number));
        }

        steps
    })
}

fn make(step: Step, ask: impl Fn(usize)) {
    match step {
        Step::PlugIn(port) => plug_in(port, &[GAMEPAD]),
        Step::PlugInTwo(port) => plug_in(port, &[GAMEPAD, KEYBOARD, SECOND_GAMEPAD]),
        Step::PlugInWithoutEndpoint(port) => plug_in_without_endpoint(port, &[GAMEPAD]),
        Step::Unplug(port) => unplug(port),
        Step::RemoveAgain(port) => remove_again(port),
        Step::Succeed(index, length) => succeed(index, length),
        Step::Fail(index, length) => fail_transfer(index, length),
        Step::EndClose(index) => {
            let close = with(|kernel| {
                kernel.event(Event::CloseEnds { index });
                kernel.closes[index]
            });
            end_closes(vec![close]);
        }
        Step::EndAllCloses => {
            with(|kernel| kernel.event(Event::AllClosesEnd));
            end_closes(with(|kernel| kernel.closes.clone()));
        }
        Step::Expire(index) => expire(index),
        Step::ExpireLater(index) => expire_later(index),
        Step::CallDue(index) => call_due(index),
        Step::CallQueued => call_queued(),
        Step::Ask(number) => {
            with(|kernel| kernel.event(Event::Asked { number }));
            ask(number);
        }
    }
}

/// The length of the sequences: `default`, or what `SIMULATION_STEPS` says.
pub fn steps(default: usize) -> usize {
    match std::env::var("SIMULATION_STEPS") {
        Ok(steps) => steps.parse().expect("SIMULATION_STEPS is a number"),
        Err(_) => default,
    }
}

/// Runs every sequence of `steps` steps, each from the state that [`finish`]
/// and `reset` leave, and returns how many there are. `reset` drops what the
/// driver kept over the removal of a device.
pub fn run_sequences(steps: usize, reset: impl Fn()) -> usize {
    run_sequences_with(steps, 0, |_| {}, reset)
}

/// As [`run_sequences`], where a step can also be one of `requests` things
/// that other threads ask of the driver between its routines.
pub fn run_sequences_with(
    steps: usize,
    requests: usize,
    ask: impl Fn(usize),
    reset: impl Fn(),
) -> usize {
    let mut sequences = 0;

    CHOICES.with_borrow_mut(|choices| choices.exploring = true);
    loop {
        CHOICES.with_borrow_mut(|choices| choices.place = 0);
        with(|kernel| kernel.events.clear());
        for _ in 0..steps {
            let possible = possible_steps(requests);
            make(possible[choose(possible.len())], &ask);
        }
        finish();
        reset();
        sequences += 1;

        let more = CHOICES.with_borrow_mut(|choices| {
            choices.chosen.truncate(choices.place);
            while let Some(last) = choices.chosen.last_mut() {
                last.chosen += 1;
                if last.chosen < last.count {
                    return true;
                }
                choices.chosen.pop();
            }

            false
        });
        if !more {
            break;
        }
    }
    CHOICES.with_borrow_mut(|choices| choices.exploring = false);

    sequences
}

/// Loads the module of `drivers` drivers, first with physical memory for only
/// some of them, which must leave nothing behind.
pub fn load(enter: Enter, drivers: usize) {
    const ATTACH: u32 = 1;

    for allocations in 0..drivers {
        with(|kernel| kernel.allocations_left = allocations);
        // SAFETY: the simulation is the loader.
        assert!(!unsafe { enter(0, ATTACH, 0) }.get());
        with(|kernel| {
            kernel.check(kernel.drivers.is_empty(), "registered without memory");
            kernel.check(kernel.memory.is_empty(), "memory was not freed");
        });
    }

    with(|kernel| kernel.allocations_left = drivers);
    // SAFETY: as above.
    assert!(unsafe { enter(0, ATTACH, 0) }.get());
    with(|kernel| {
        kernel.check(
            kernel.drivers.len() == drivers,
            "a driver is not registered",
        );
    });
}

/// The driver serves `devices` gamepads and does not claim one more.
pub fn check_room(devices: usize) {
    for port in 0..devices {
        plug_in(port, &[GAMEPAD]);
        with(|kernel| {
            kernel.check(
                kernel.is_plugged(port),
                format_args!("no room for device {port} of {devices}"),
            );
        });
    }

    plug_in(devices, &[GAMEPAD]);
    with(|kernel| {
        kernel.check(
            !kernel.is_plugged(devices),
            "a device was claimed without room for it",
        );
    });
    finish();
}

/// What the driver printed since the last call.
pub fn take_output() -> String {
    with(|kernel| std::mem::take(&mut kernel.output))
}

#[unsafe(no_mangle)]
extern "C" fn SimulationPrint(format: *const u8, arguments: *const u32, count: usize) {
    // SAFETY: `debug_print!` passes a C string and a slice.
    let (format, arguments) = unsafe {
        (
            CStr::from_ptr(format.cast::<c_char>()),
            std::slice::from_raw_parts(arguments, count),
        )
    };
    let mut arguments = arguments.iter();
    let mut parts = format.to_str().expect("a format is ASCII").split('%');
    let mut text = parts.next().unwrap_or_default().to_owned();

    for part in parts {
        let end = part.find(char::is_alphabetic).expect("a conversion");
        let (flags, rest) = part.split_at(end);
        let argument = arguments.next().expect("an argument for each conversion");
        let width = flags.trim_start_matches('0').parse().unwrap_or(0);
        match rest.as_bytes()[0] {
            b'X' => text += &format!("{argument:0width$X}"),
            b'u' => text += &format!("{argument:width$}"),
            other => panic!("the simulation does not print %{}", char::from(other)),
        }
        text += &rest[1..];
    }

    with(|kernel| kernel.output += &text);
}

#[unsafe(no_mangle)]
extern "C" fn MmAllocatePhysicalMemory(
    region: u32,
    length: usize,
    protect: PageProtection,
) -> *mut u8 {
    with(|kernel| {
        kernel.check(!kernel.in_driver, "an allocation at DISPATCH_LEVEL");
        kernel.check(
            region == MemoryRegion::System as u32 && protect == PageProtection::READWRITE,
            "an allocation with a wrong region or protection",
        );
        if kernel.allocations_left == 0 {
            return std::ptr::null_mut();
        }
        kernel.allocations_left -= 1;

        let layout = Layout::from_size_align(length, 4096).expect("a length of pages");
        // SAFETY: the driver never allocates nothing.
        let base = NonNull::new(unsafe { std::alloc::alloc(layout) }).expect("memory");
        kernel.memory.push((base, layout));

        base.as_ptr()
    })
}

#[unsafe(no_mangle)]
extern "C" fn MmFreePhysicalMemory(_region: u32, base: *mut u8) {
    with(|kernel| {
        kernel.check(
            kernel.drivers.is_empty(),
            "a registered driver frees memory",
        );
        let index = kernel
            .memory
            .iter()
            .position(|(memory, _)| memory.as_ptr() == base);
        let Some((_, layout)) = index.map(|index| kernel.memory.remove(index)) else {
            kernel.fail("a release without an allocation");
        };

        // SAFETY: `MmAllocatePhysicalMemory` got it with this layout.
        unsafe { std::alloc::dealloc(base, layout) };
    });
}

/// The threads that the module has started since the last call. None of them
/// runs by itself.
pub fn take_threads() -> Vec<(StartRoutine, ThreadCreationFlags)> {
    with(|kernel| {
        kernel.check(kernel.open_handles == 0, "the handle of a thread is open");

        std::mem::take(&mut kernel.threads)
    })
}

/// Whether the next threads cannot be started.
pub fn refuse_threads(refuse: bool) {
    with(|kernel| kernel.no_threads = refuse);
}

#[unsafe(no_mangle)]
unsafe extern "C" fn ExCreateThread(
    thread: *mut Handle,
    _stack_size: usize,
    _id: *mut Handle,
    _system_routine: Option<unsafe extern "C" fn()>,
    start: StartRoutine,
    _context: *mut c_void,
    flags: ThreadCreationFlags,
) -> NtStatus {
    with(|kernel| {
        kernel.check(
            flags.contains(ThreadCreationFlags::SYSTEM_PROCESS),
            "a thread of a module that ends with the title",
        );
        if kernel.no_threads {
            return INSUFFICIENT_RESOURCES;
        }
        kernel.threads.push((start, flags));
        kernel.open_handles += 1;
        // SAFETY: the caller passes the address of its handle.
        unsafe { *thread = Handle::from_raw(kernel.threads.len() as u32) };

        SUCCESS
    })
}

#[unsafe(no_mangle)]
extern "C" fn NtClose(handle: Handle) -> NtStatus {
    with(|kernel| {
        kernel.check(
            !handle.is_null() && kernel.open_handles != 0,
            "a close of no handle",
        );
        kernel.open_handles -= 1;
    });

    SUCCESS
}

#[unsafe(no_mangle)]
extern "C" fn KeQueryInterruptTime() -> u64 {
    time()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn KeInitializeDpc(
    call: *mut Kdpc,
    routine: DeferredRoutine,
    context: *mut c_void,
) {
    let is_queued = QUEUED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .any(|queued| queued.0.as_ptr() == call);
    with(|kernel| {
        kernel.check(
            !is_queued && kernel.due_calls.iter().all(|due| due.as_ptr() != call),
            "a call is initialized while the kernel has it",
        );
        kernel.calls.retain(|other| other.call != call);
        kernel.calls.push(DeferredCall {
            call,
            routine,
            context,
        });
    });
    // SAFETY: the driver passes the address of its call.
    unsafe { call.write_bytes(0, 1) };
}

#[unsafe(no_mangle)]
extern "C" fn KeInitializeTimerEx(timer: *mut Ktimer, _kind: TimerType, _process: ProcessType) {
    with(|kernel| {
        kernel.check(!kernel.in_driver, "a timer is initialized while it is used");
        kernel.initialized_timers.push(timer);
    });
}

/// On any thread.
#[unsafe(no_mangle)]
extern "C" fn KeInsertQueueDpc(call: *mut Kdpc, _argument1: u32, _argument2: u32) -> Boolean {
    let call = NonNull::new(call).expect("a call");
    let mut queued = QUEUED.lock().unwrap_or_else(PoisonError::into_inner);
    let is_new = queued.iter().all(|other| other.0 != call);
    if is_new {
        queued.push(QueuedCall(call));
    }

    Boolean::from(is_new)
}

/// On any thread.
#[unsafe(no_mangle)]
unsafe extern "C" fn KfAcquireSpinLock(lock: *mut KspinLock) -> Irql {
    // Far more than another thread needs for its work with the lock.
    const PATIENCE: usize = 100_000_000;

    // SAFETY: the driver passes a word that only these functions use.
    let lock = unsafe { AtomicU32::from_ptr(lock.cast()) };
    for _ in 0..PATIENCE {
        if lock
            .compare_exchange_weak(0, 1, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            return Irql::DISPATCH;
        }
        std::thread::yield_now();
    }

    eprintln!("a spin lock that is never released");
    std::process::abort();
}

#[unsafe(no_mangle)]
unsafe extern "C" fn KfReleaseSpinLock(lock: *mut KspinLock, _level: Irql) {
    // SAFETY: as above.
    unsafe { AtomicU32::from_ptr(lock.cast()) }.store(0, Ordering::Release);
}

#[unsafe(no_mangle)]
extern "C" fn KeSetTimerEx(
    timer: *mut Ktimer,
    due_time: i64,
    period: u32,
    call: *mut Kdpc,
) -> Boolean8 {
    with(|kernel| {
        kernel.check(kernel.in_driver, "a timer is set outside the routines");
        kernel.check(
            kernel.initialized_timers.contains(&timer)
                && kernel.calls.iter().any(|known| known.call == call),
            "a timer that is not initialized",
        );
        kernel.check(
            due_time < 0 && period == 0,
            "a time that is not from now on",
        );

        let before = kernel.timers.len();
        kernel.timers.retain(|set| set.timer != timer);
        kernel.timers.push(SetTimer {
            timer,
            call: NonNull::new(call).expect("checked before"),
            due: kernel.time.saturating_add(due_time.unsigned_abs()),
        });

        Boolean8(u32::from(kernel.timers.len() == before))
    })
}

#[unsafe(no_mangle)]
extern "C" fn KeCancelTimer(timer: *mut Ktimer) -> Boolean8 {
    with(|kernel| {
        kernel.check(
            kernel.initialized_timers.contains(&timer),
            "a timer that is not initialized",
        );
        let before = kernel.timers.len();
        kernel.timers.retain(|set| set.timer != timer);

        Boolean8(u32::from(kernel.timers.len() != before))
    })
}

#[unsafe(no_mangle)]
extern "C" fn UsbdRegisterDriverObject(driver: NonNull<DriverObject>) {
    with(|kernel| {
        kernel.check(!kernel.drivers.contains(&driver), "registered twice");
        kernel.drivers.push(driver);
    });
}

#[unsafe(no_mangle)]
extern "C" fn UsbdAddDeviceComplete(address: NonNull<DeviceNode>, status: NtStatus) {
    with(|kernel| {
        let node = kernel.node(address, "UsbdAddDeviceComplete");
        let id = node.id;
        kernel.check(node.phase == Phase::Offered, "a second answer to an offer");
        kernel.answers += 1;

        if status.is_success() {
            kernel.event(Event::Served);
            for node in &mut kernel.nodes {
                if node.id == id {
                    node.phase = Phase::Served;
                    node.device_descriptor = None;
                    node.endpoint_descriptors.clear();
                }
            }
            return;
        }

        kernel.event(Event::Refused);
        kernel.check(
            kernel.endpoints.iter().all(|endpoint| endpoint.node != id),
            "a device was refused with an endpoint, which the kernel still closes",
        );
        kernel.nodes.retain(|node| node.id != id);
    });
}

#[unsafe(no_mangle)]
extern "C" fn UsbdRemoveDeviceComplete(address: NonNull<DeviceNode>) {
    with(|kernel| {
        let node = kernel.node(address, "UsbdRemoveDeviceComplete");
        let id = node.id;
        kernel.check(
            node.phase == Phase::Removing,
            "UsbdRemoveDeviceComplete without RemoveDevice",
        );
        kernel.check(
            kernel.endpoints.iter().all(|endpoint| endpoint.node != id),
            "a removed device still has an endpoint",
        );
        kernel.check(
            kernel.runs.iter().all(|run| run.node != id),
            "a removed device still has a transfer",
        );
        kernel.check(
            kernel.closes.iter().all(|close| close.node != id),
            "a removed device still has a close request",
        );

        kernel.event(Event::GivenBack);
        kernel.nodes.retain(|node| node.id != id);
    });
}

#[unsafe(no_mangle)]
extern "C" fn UsbdGetDeviceDescriptor(address: NonNull<DeviceNode>) -> NonNull<DeviceDescriptor> {
    with(|kernel| {
        let node = kernel.node(address, "UsbdGetDeviceDescriptor");
        match &node.device_descriptor {
            Some(descriptor) => descriptor.address().cast(),
            None => kernel.fail("UsbdGetDeviceDescriptor after the answer"),
        }
    })
}

#[unsafe(no_mangle)]
extern "C" fn UsbdGetEndpointDescriptor(
    address: NonNull<DeviceNode>,
    index: u32,
    transfer_type: u32,
    direction: u32,
) -> Option<NonNull<RawEndpointDescriptor>> {
    with(|kernel| {
        let node = kernel.node(address, "UsbdGetEndpointDescriptor");
        kernel.check(
            node.phase == Phase::Offered,
            "UsbdGetEndpointDescriptor after the answer",
        );

        node.endpoints
            .iter()
            .zip(&node.endpoint_descriptors)
            .filter(|(endpoint, _)| {
                transfer_type == u32::from(endpoint.attributes)
                    && u32::from(endpoint.address >> 7) == direction
            })
            .nth(index as usize)
            .map(|(_, descriptor)| descriptor.address())
    })
}

#[unsafe(no_mangle)]
extern "C" fn UsbdOpenDefaultEndpoint(
    address: NonNull<DeviceNode>,
    endpoint: *mut Option<EndpointHandle>,
) -> NtStatus {
    with(|kernel| {
        let node = kernel.node(address, "UsbdOpenDefaultEndpoint");
        kernel.check(node.plugged, "UsbdOpenDefaultEndpoint for a removed device");

        // SAFETY: the driver passes the address of a field.
        unsafe { *endpoint = Some(node.default_endpoint()) };
        SUCCESS
    })
}

#[unsafe(no_mangle)]
extern "C" fn UsbdOpenEndpoint(
    address: NonNull<DeviceNode>,
    transfer_type: u32,
    endpoint_address: u32,
    packet_size: u32,
    interval: u32,
    endpoint: *mut Option<EndpointHandle>,
) -> NtStatus {
    with(|kernel| {
        let node = kernel.node(address, "UsbdOpenEndpoint");
        let id = node.id;
        kernel.check(node.plugged, "UsbdOpenEndpoint for a removed device");
        kernel.check(
            packet_size != 0,
            "an endpoint with packets of 0 bytes stops the kernel",
        );
        kernel.check(
            transfer_type == u32::from(BULK) || transfer_type == u32::from(INTERRUPT),
            "the transfers of a driver would run on an endpoint of another type",
        );
        kernel.check(
            node.endpoints.iter().any(|known| {
                u32::from(known.address) == endpoint_address
                    && u32::from(known.attributes) == transfer_type
                    && u32::from(known.packet_size) == packet_size
                    && u32::from(known.interval) == interval
            }),
            "UsbdOpenEndpoint: not an endpoint of the device",
        );

        // SAFETY: the driver passes the address of a field.
        unsafe { *endpoint = None };
        if kernel.failures != 0 {
            kernel.failures -= 1;
            return INSUFFICIENT_RESOURCES;
        }

        let opened = Endpoint {
            memory: Owned::new(0),
            node: id,
            address: endpoint_address as u8,
            halted: false,
        };
        // SAFETY: as above.
        unsafe { *endpoint = Some(opened.handle()) };
        kernel.endpoints.push(opened);
        SUCCESS
    })
}

#[unsafe(no_mangle)]
extern "C" fn UsbdResetEndpoint(address: NonNull<DeviceNode>, endpoint: EndpointHandle) {
    with(|kernel| {
        let node = kernel.node(address, "UsbdResetEndpoint");
        kernel.check(node.plugged, "UsbdResetEndpoint for a removed device");

        kernel.endpoint(Some(endpoint), "UsbdResetEndpoint").halted = false;
    });
}

#[unsafe(no_mangle)]
extern "C" fn UsbdQueueAsyncTransfer(
    address: NonNull<DeviceNode>,
    transfer: NonNull<AsyncTransfer>,
) {
    with(|kernel| {
        // SAFETY: the driver passes a live transfer.
        let fields = unsafe { transfer_fields(transfer) };
        let node = kernel.node(address, "UsbdQueueAsyncTransfer");
        let id = node.id;
        let length = fields.length as usize;
        kernel.check(node.plugged, "a transfer for a removed device");
        kernel.check(
            kernel.runs.iter().all(|run| run.transfer != transfer),
            "a transfer was started while it ran",
        );
        kernel.check(
            fields.routine != 0,
            "a transfer without a completion routine",
        );

        let input = if fields.endpoint == Some(node.default_endpoint()) {
            // SAFETY: a transfer on the default endpoint is a control transfer.
            let setup = unsafe { transfer.cast::<ControlTransfer>().as_ref() }.setup;
            let input = setup.request_type & DEVICE_TO_HOST != 0;
            kernel.check(
                usize::from(setup.length.get()) == length
                    && fields.buffer.is_some() == (length != 0),
                "a request with a wrong length",
            );
            kernel.check(
                kernel
                    .closes
                    .iter()
                    .all(|close| !close.default || close.node != id),
                "a request after the end of the requests",
            );
            let start = fields.buffer.map_or(0, |buffer| buffer.addr().get());
            kernel.check(
                (start & PAGE_OFFSET) + length <= REQUEST_END,
                "a request with more data than one descriptor holds",
            );
            input
        } else {
            let endpoint = kernel.endpoint(fields.endpoint, "UsbdQueueAsyncTransfer");
            let (owner, input) = (endpoint.node, endpoint.address >> 7 != 0);
            kernel.check(owner == id, "a transfer on another device's endpoint");
            kernel.check(length != 0, "a transfer without data never ends");
            input
        };
        kernel.check(
            fields.allow_short == input,
            "a transfer that may or may not be short",
        );

        if let Some(buffer) = fields.buffer {
            let range = buffer.addr().get()..buffer.addr().get() + length;
            kernel.check(
                kernel.memory.iter().any(|(base, layout)| {
                    range.start >= base.addr().get()
                        && range.end <= base.addr().get() + layout.size()
                }),
                "the controller cannot reach the buffer",
            );
            kernel.check(
                kernel.runs.iter().all(|run| {
                    let Some(other) = run.fields.buffer else {
                        return true;
                    };
                    let start = other.addr().get();
                    range.end <= start || start + run.fields.length as usize <= range.start
                }),
                "two transfers with one buffer",
            );

            if !input {
                // SAFETY: the buffer is in physical memory. Miri tells whether
                // the driver wrote what the controller sends.
                let sent = unsafe { std::slice::from_raw_parts(buffer.as_ptr(), length) };
                std::hint::black_box(sent.iter().copied().max());
            }
        }

        kernel.runs.push(Run {
            transfer,
            fields,
            node: id,
            input,
        });
    });
}

#[unsafe(no_mangle)]
extern "C" fn UsbdQueueCloseDefaultEndpoint(
    address: NonNull<DeviceNode>,
    request: NonNull<AsyncRequest>,
) {
    with(|kernel| {
        let node = kernel.node(address, "UsbdQueueCloseDefaultEndpoint");
        let (id, default) = (node.id, node.default_endpoint());
        // SAFETY: the driver passes a live request.
        let fields = unsafe { close_fields(request) };
        kernel.check(
            fields.endpoint == Some(default),
            "UsbdQueueCloseDefaultEndpoint for another endpoint",
        );

        kernel.queue_close(id, request, true);
    });
}

#[unsafe(no_mangle)]
extern "C" fn UsbdQueueCloseEndpoint(address: NonNull<DeviceNode>, request: NonNull<AsyncRequest>) {
    with(|kernel| {
        let id = kernel.node(address, "UsbdQueueCloseEndpoint").id;
        // SAFETY: the driver passes a live request.
        let fields = unsafe { close_fields(request) };
        let owner = kernel
            .endpoint(fields.endpoint, "UsbdQueueCloseEndpoint")
            .node;
        kernel.check(owner == id, "a close of another device's endpoint");

        kernel.queue_close(id, request, false);
    });
}
