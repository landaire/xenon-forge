//! The threads of a module start only once nothing can unload it any more, and
//! share its state through a spin lock.

mod simulation;

use std::cell::Cell;

use xbox360_driver::Failure;
use xbox360_driver::SpinLock;
use xbox360_driver::Thread;
use xbox360_driver::ThreadClass;
use xbox360_driver::module::Component;
use xbox360_driver::module::Module;
use xbox360_driver::module::Prepared;
use xbox360_driver::sys::xboxkrnl::ThreadCreationFlags;

const ATTACH: u32 = 1;

/// How often each thread has run.
static RUNS: SpinLock<[usize; 2]> = SpinLock::new([0; 2]);

/// Has the thread before it in the list and the registration that can fail.
struct Early;
struct Late;
struct Filter;
struct PreparedFilter;

thread_local! {
    static REFUSED: Cell<bool> = const { Cell::new(false) };
}

impl Thread for Early {
    const CLASS: ThreadClass = ThreadClass::High;

    fn run() {
        RUNS.with(|runs| runs[0] += 1);
    }
}

impl Thread for Late {
    fn run() {
        RUNS.with(|runs| runs[1] += 1);
    }
}

// SAFETY: there is no contract to keep.
unsafe impl Component for Filter {
    type Prepared = PreparedFilter;

    unsafe fn prepare(_module: Module) -> Result<PreparedFilter, Failure> {
        Ok(PreparedFilter)
    }
}

impl Prepared for PreparedFilter {
    const REFUSABLE: usize = 1;

    fn try_register(&mut self) -> Result<(), Failure> {
        if REFUSED.get() {
            Err(Failure::UNSUCCESSFUL)
        } else {
            Ok(())
        }
    }

    fn register(self) {}

    fn discard(self) {}
}

xbox360_driver::thread!(Early);
xbox360_driver::thread!(Late);
xbox360_driver::module!(Early, Filter, Late);

fn load() -> bool {
    // SAFETY: the test is the loader.
    unsafe { __driver_module_enter(0, ATTACH, 0) }.get()
}

#[test]
fn threads_start_when_the_module_stays() {
    REFUSED.set(true);
    assert!(!load());
    assert!(simulation::take_threads().is_empty());

    REFUSED.set(false);
    assert!(load());
    let threads = simulation::take_threads();
    let flags: Vec<_> = threads.iter().map(|thread| thread.1).collect();
    assert_eq!(
        flags,
        [
            ThreadCreationFlags::SYSTEM_PROCESS | ThreadCreationFlags::PRIORITY_CLASS_13,
            ThreadCreationFlags::SYSTEM_PROCESS,
        ]
    );
    for (start, _) in threads {
        // SAFETY: the test is the kernel, and runs each once.
        unsafe { start(std::ptr::null_mut()) };
    }
    assert_eq!(RUNS.with(|runs| *runs), [1, 1]);

    // The filter is registered, so the module stays without its threads.
    simulation::refuse_threads(true);
    assert!(load());
    assert!(simulation::take_threads().is_empty());
    assert_eq!(
        simulation::take_output(),
        "a thread of a module did not start, status C000009A\n".repeat(2)
    );
}
