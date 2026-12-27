/* What a driver of the simulated kernel may call besides the kernel's functions. */

#ifndef SIMULATION_H
#define SIMULATION_H

#ifdef __cplusplus
extern "C" {
#endif

/* The handle of the module that DllMain gets. */
#define SIMULATION_MODULE ((HANDLE)0x91C00000)

/*
 * A number below Count. The simulation runs a sequence once for every number,
 * so a driver that asks here what to do is tested with each of its answers.
 * Outside the sequences it is 0, or once that of SimulationChooseNext.
 */
unsigned SimulationChoose(unsigned Count);

/* Ends the test with a message and the events of the sequence. */
__attribute__((noreturn, format(printf, 1, 2))) void SimulationFail(const char *Format, ...);

/*
 * Called when every device is removed and the kernel has finished with it, before
 * the test that the driver can serve as many devices as at the start. A driver
 * that keeps handles over a removal gives them up here. The default does nothing.
 */
void SimulationReset(void);

/*
 * Called once before the sequences, for tests of one thing after the other. It
 * may call the functions below, and leaves no device. The default does nothing.
 */
void SimulationCases(void);

/* The next SimulationChoose returns `Next`. */
void SimulationChooseNext(unsigned Next);

/* Plugs a gamepad in at port 0. */
void SimulationPlugIn(void);

/* Takes the device at port 0 out; its closes go on. */
void SimulationUnplug(void);

/* How many transfers run, and the end of number `Index`, the oldest first. */
unsigned SimulationTransfers(void);
void SimulationEndTransfer(unsigned Index, unsigned Length);
void SimulationFailTransfer(unsigned Index);

/* What transfer `Index` sends to the device. */
const unsigned char *SimulationSent(unsigned Index, unsigned *Length);

/* In units of 100 ns. It goes on when a timer expires. */
unsigned long long SimulationTime(void);

/*
 * How many timers are set, and the end of number `Index`: the kernel calls its routine at once, or
 * later with SimulationCallDue, for call `Index` of those that are left.
 */
unsigned SimulationTimers(void);
void SimulationExpire(unsigned Index);
void SimulationExpireLater(unsigned Index);
void SimulationCallDue(unsigned Index);

/* How many deferred calls wait in the queue, and the first of them. */
unsigned SimulationQueued(void);
void SimulationCallQueued(void);

/* How many threads the module has started, and the flags and the run of number `Index`. */
unsigned SimulationThreads(void);
unsigned SimulationThreadFlags(unsigned Index);
void SimulationRunThread(unsigned Index);

/* Fails when this thread has a spin lock. */
void SimulationCheckUnlocked(void);

/*
 * What another thread does between two steps of a sequence: SimulationRequest is called with a
 * number below SimulationRequests(). The defaults are nothing and 0.
 */
unsigned SimulationRequests(void);
void SimulationRequest(unsigned Request);

/* Ends all closes. */
void SimulationEndCloses(void);

/* How many endpoints are open or closing. */
unsigned SimulationEndpoints(void);

/* Takes out all devices and lets the kernel finish. */
void SimulationFinish(void);

/* The module serves `Count` gamepads and does not claim one more. */
void SimulationCheckRoom(unsigned Count);

#ifdef __cplusplus
}
#endif

#endif
