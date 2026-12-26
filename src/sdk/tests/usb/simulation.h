/* What a driver of the simulated kernel may call besides the kernel's functions. */

#ifndef SIMULATION_H
#define SIMULATION_H

#ifdef __cplusplus
extern "C" {
#endif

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
