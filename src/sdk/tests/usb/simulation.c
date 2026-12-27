/*
 * Runs the USB drivers of a module on the host, against a simulation of the
 * kernel's USB functions that makes the calls of the kernel in every order and
 * checks each call of the drivers.
 *
 * The order is that of the kernel: the drivers are asked for one interface after
 * the other, and the one that claims it must answer before AddDevice returns. A
 * transfer may end at any time until the close of its endpoint does; those that
 * did not end by then are cancelled just before. No function calls a driver back
 * before it returns.
 *
 * DEVICES is the number of gamepads that the module serves, and STEPS the length
 * of the sequences. The program prints what the drivers print for some of them.
 *
 * With ODD_KERNEL the kernel also does what it does only when something else is
 * at fault: it counts more bytes than a transfer asked for, and it removes a
 * device a second time, as when the driver of another interface answers late. It
 * also cancels as its driver of high-speed controllers does, without a count.
 *
 * A timer expires in two steps, as in the kernel: it leaves the list, and later its routine is
 * called, which a stop in between does not prevent. Calls for the queue and spin locks may come
 * from other threads.
 */

#include "simulation.h"

#include <xbox360/xboxkrnl.h>
#include <xbox360/xboxkrnl/ntstatus.h>
#include <xbox360/xboxkrnl/usbd.h>

#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* The limits of a sequence, which the driver cannot reach with a few devices. */
#define NODES_MAX       128
#define ENDPOINTS_MAX   64
#define RUNS_MAX        64
#define CLOSES_MAX      64
#define MOVES_MAX       256
#define CHOICES_MAX     1024
#define EVENTS_MAX      1024
#define ALLOCATIONS_MAX 8
#define DRIVERS_MAX     8
#define TIMERS_MAX      64
#define THREADS_MAX     4
#define CALLS_MAX       256

/* What the driver finds in memory that is not its own any more. */
#define GONE 0xDD
/* What it leaves in a buffer that the controller has. */
#define UNTOUCHED 0xA5

/* Of an endpoint that cannot be opened: STATUS_NO_MEMORY, which no driver returns itself. */
#define OPEN_FAILURE ((NTSTATUS)0xC0000017)

#define DIRECTION_IN 0x80

#ifndef ODD_KERNEL
#define ODD_KERNEL 0
#endif

/*
 * The most bytes of a request on a high-speed controller, from the begin of the page in which
 * its buffer starts.
 */
#define REQUEST_END 0x5000
#define PAGE_OFFSET 0xFFF

#define BULK      USB_ENDPOINT_TRANSFER_TYPE_BULK
#define INTERRUPT USB_ENDPOINT_TRANSFER_TYPE_INTERRUPT

/* An interface of a simulated device. */
typedef struct _INTERFACE {
    UCHAR Class;
    UCHAR Protocol;
    ULONG EndpointCount;
    struct {
        UCHAR Address;
        UCHAR Type;
        USHORT PacketSize;
        UCHAR Interval;
    } Endpoints[2];
} INTERFACE;

static const INTERFACE Gamepad = {3, 0, 2, {{0x81, INTERRUPT, 8, 4}, {0x02, INTERRUPT, 8, 4}}};
static const INTERFACE SecondGamepad = {
    3, 0, 2, {{0x83, INTERRUPT, 8, 4}, {0x04, INTERRUPT, 8, 4}}};
/* No real keyboard has a bulk endpoint; it stands for the devices that have one. */
static const INTERFACE Keyboard = {3, 1, 1, {{0x82, BULK, 8, 0}}};
static const INTERFACE NoInput = {3, 0, 1, {{0x02, INTERRUPT, 8, 4}}};
static const INTERFACE EmptyPackets = {3, 0, 1, {{0x81, INTERRUPT, 0, 4}}};
static const INTERFACE LongPackets = {3, 0, 1, {{0x81, INTERRUPT, 0x7FF, 4}}};

typedef enum _PHASE {
    OFFERED,  /* AddDevice runs */
    SERVED,   /* the driver said yes */
    REMOVING, /* RemoveDevice was called */
    RETIRED,  /* the driver must not use it */
} PHASE;

typedef struct _NODE {
    USBD_DEVICE_NODE Node;
    PUSBD_DRIVER_OBJECT Driver;
    PHASE Phase;
    BOOL Plugged;
    ULONG Port;
    const INTERFACE *Interface;
    /* The kernel's own memory, which it uses again after the answer. */
    USB_ENDPOINT_DESCRIPTOR Descriptors[2];
    PUSBD_ENDPOINT Default;
} NODE;

/* An open endpoint. Those of Defaults are the default endpoints of the ports. */
struct _USBD_ENDPOINT {
    NODE *Owner; /* NULL: free */
    ULONG Address;
    BOOL Halted; /* a transfer failed and the driver did not reset it */
};

/* A transfer that the driver started. */
typedef struct _RUN {
    PUSBD_ASYNC_TRANSFER Request;
    USBD_CONTROL_TRANSFER Copy;
    NODE *Owner;
    BOOL Input; /* the controller writes to the buffer */
} RUN;

typedef struct _CLOSE {
    PUSBD_ASYNC_REQUEST Request;
    USBD_ASYNC_REQUEST Copy;
    NODE *Owner;  /* its transfers end first */
    BOOL Default; /* the endpoint stays */
} CLOSE;

/* In the order of their registration, in which the kernel asks them. */
static PUSBD_DRIVER_OBJECT Drivers[DRIVERS_MAX];
static ULONG DriverCount;
static struct {
    PUCHAR Base;
    SIZE_T Size;
} Allocations[ALLOCATIONS_MAX];
static ULONG AllocationCount;
static ULONG AllocationsLeft; /* how many there is physical memory for */

static NODE *Nodes[NODES_MAX];
static ULONG NodeCount;
static struct _USBD_ENDPOINT Endpoints[ENDPOINTS_MAX];
static struct _USBD_ENDPOINT Defaults[DEVICES + 1];
static RUN Runs[RUNS_MAX];
static ULONG RunCount;
static CLOSE Closes[CLOSES_MAX];
static ULONG CloseCount;

/* A timer that is set. */
typedef struct _TIMER {
    PKTIMER Timer;
    PKDPC Call;
    ULONGLONG Due;
} TIMER;

static TIMER Timers[TIMERS_MAX];
static ULONG TimerCount;
static PKDPC DueCalls[CALLS_MAX]; /* of timers that left the list */
static ULONG DueCount;
static ULONGLONG Time = 1000;

/* Every thread puts calls in the queue, so it has a lock. */
static KSPIN_LOCK QueueLock;
static PKDPC Queue[CALLS_MAX];
static ULONG QueueCount;
static _Thread_local ULONG LocksHeld;

/* The threads that the module has started, and how many of their handles are open. */
static struct {
    PKSTART_ROUTINE Routine;
    ULONG Flags;
} Threads[THREADS_MAX];
static ULONG ThreadCount;
static ULONG HandleCount;

static BOOL InDriver; /* a routine of the driver runs */
static ULONG Answers;
static BOOL OpenFails;
static BOOL Prints;

/* The numbers of the sequence, and how many there are at each place. */
static unsigned Choices[CHOICES_MAX];
static unsigned Counts[CHOICES_MAX];
static unsigned ChoiceCount;
static unsigned Place;
static BOOL Exploring;
static unsigned NextChoice; /* outside the sequences */

/* The events of the sequence, for the message of a failure. */
static struct {
    const char *Format;
    ULONG Values[2];
} Events[EVENTS_MAX];
static ULONG EventCount;

static void Event(const char *Format, ULONG First, ULONG Second) {
    if (EventCount < EVENTS_MAX) {
        Events[EventCount].Format = Format;
        Events[EventCount].Values[0] = First;
        Events[EventCount++].Values[1] = Second;
    }
}

void SimulationFail(const char *Format, ...) {
    va_list Arguments;
    ULONG Index;

    fflush(stdout);
    va_start(Arguments, Format);
    vfprintf(stderr, Format, Arguments);
    va_end(Arguments);
    fprintf(stderr, "\nafter\n");
    for (Index = 0; Index < EventCount; Index++) {
        fprintf(stderr, "    ");
        fprintf(stderr, Events[Index].Format, Events[Index].Values[0], Events[Index].Values[1]);
        fprintf(stderr, "\n");
    }
    exit(1);
}

#define CHECK(Condition, ...)                                                                      \
    do {                                                                                           \
        if (!(Condition)) {                                                                        \
            SimulationFail(__VA_ARGS__);                                                           \
        }                                                                                          \
    } while (0)

unsigned SimulationChoose(unsigned Count) {
    if (!Exploring) {
        unsigned Next = NextChoice;

        NextChoice = 0;
        return Next;
    }
    CHECK(Place < CHOICES_MAX, "a sequence with too many choices");
    if (Place == ChoiceCount) {
        Choices[ChoiceCount] = 0;
        Counts[ChoiceCount++] = Count;
    }
    CHECK(Counts[Place] == Count, "the sequence does not repeat");
    return Choices[Place++];
}

__attribute__((weak)) void SimulationReset(void) {}
__attribute__((weak)) void SimulationCases(void) {}
__attribute__((weak)) unsigned SimulationRequests(void) { return 0; }
__attribute__((weak)) void SimulationRequest(unsigned Request) { (void)Request; }

void SimulationChooseNext(unsigned Next) { NextChoice = Next; }

/* The device of a call, which the kernel must not have back. */
static NODE *UseNode(PUSBD_DEVICE_NODE Device, const char *Call) {
    ULONG Index;

    CHECK(InDriver, "%s outside the routines of the driver", Call);
    for (Index = 0; Index < NodeCount; Index++) {
        if (&Nodes[Index]->Node == Device) {
            CHECK(Nodes[Index]->Phase != RETIRED, "%s for a device that the kernel has back", Call);
            return Nodes[Index];
        }
    }
    SimulationFail("%s for an unknown device", Call);
}

/* The kernel uses the memory of the device for something else. */
static void Retire(NODE *Node) {
    Node->Phase = RETIRED;
    Node->Plugged = FALSE;
    memset(&Node->Node, GONE, sizeof(Node->Node));
}

static BOOL IsClosing(PUSBD_ENDPOINT Endpoint, const NODE *Owner) {
    ULONG Index;

    for (Index = 0; Index < CloseCount; Index++) {
        if (Closes[Index].Copy.EndpointHandle == Endpoint && Closes[Index].Owner == Owner) {
            return TRUE;
        }
    }
    return FALSE;
}

/* The endpoint of a call, which must be open for the device. */
static PUSBD_ENDPOINT UseEndpoint(NODE *Owner, PUSBD_ENDPOINT Endpoint, const char *Call) {
    ULONG Index;

    CHECK(!IsClosing(Endpoint, Owner), "%s on an endpoint that is closing", Call);
    if (Endpoint == Owner->Default) {
        return Endpoint;
    }
    for (Index = 0; Index < ENDPOINTS_MAX; Index++) {
        if (&Endpoints[Index] == Endpoint && Endpoint->Owner != NULL) {
            CHECK(Endpoint->Owner == Owner, "%s on an endpoint of another device", Call);
            return Endpoint;
        }
    }
    SimulationFail("%s on an endpoint that is not open", Call);
}

/*
 * Ends a transfer after Length bytes and counts Counted. What the driver may not change while it
 * runs is as it was.
 */
static void EndRunCounting(ULONG Index, NTSTATUS Status, ULONG Length, ULONG Counted) {
    static const UCHAR Report[] = {0x80, 0x80, 0x80, 0x80, 0x08, 0x00, 0x11, 0x22};
    RUN Run = Runs[Index];
    PUCHAR Buffer = Run.Copy.Transfer.TransferBuffer;
    ULONG Byte;

    memmove(&Runs[Index], &Runs[Index + 1], (--RunCount - Index) * sizeof(RUN));
    CHECK(memcmp(Run.Request, &Run.Copy.Transfer, sizeof(Run.Copy.Transfer)) == 0,
          "a transfer was changed while it ran");
    for (Byte = 0; Run.Input && Byte < Run.Copy.Transfer.TransferLength; Byte++) {
        CHECK(Buffer[Byte] == UNTOUCHED, "a buffer was written while the controller had it");
    }
    for (Byte = 0; Run.Input && Byte < Length; Byte++) {
        Buffer[Byte] = Report[Byte % sizeof(Report)];
    }
    if (!NT_SUCCESS(Status) && Status != STATUS_CANCELLED &&
        Run.Copy.Transfer.EndpointHandle != Run.Owner->Default) {
        Run.Copy.Transfer.EndpointHandle->Halted = TRUE;
    }
    Run.Request->TransferLengthCompleted = Counted;
    InDriver = TRUE;
    Run.Copy.Transfer.CompletionRoutine.Entry(Run.Request, Status);
    InDriver = FALSE;
}

static void EndRun(ULONG Index, NTSTATUS Status, ULONG Length) {
    EndRunCounting(Index, Status, Length, Length);
}

/*
 * Cancels the transfers of an endpoint that closes; of the first a part may have come. Without a
 * count a transfer keeps the one that it was queued with.
 */
static void CancelRuns(const CLOSE *Close) {
    BOOL IsFirst = TRUE;
    ULONG Run;

    for (Run = 0; Run < RunCount;) {
        const USBD_ASYNC_TRANSFER *Transfer = &Runs[Run].Copy.Transfer;

        if (Runs[Run].Owner == Close->Owner &&
            Transfer->EndpointHandle == Close->Copy.EndpointHandle) {
            if (!ODD_KERNEL && IsFirst && Transfer->TransferLength != 0) {
                EndRun(Run, STATUS_CANCELLED, 1);
            } else {
                EndRunCounting(Run, STATUS_CANCELLED, 0, Transfer->TransferLengthCompleted);
            }
            IsFirst = FALSE;
            Run = 0;
        } else {
            Run++;
        }
    }
}

static void EndClose(const CLOSE *Close) {
    ULONG Known = 0;

    while (Closes[Known].Request != Close->Request) {
        Known++;
    }
    memmove(&Closes[Known], &Closes[Known + 1], (--CloseCount - Known) * sizeof(CLOSE));
    CHECK(memcmp(Close->Request, &Close->Copy, sizeof(USBD_ASYNC_REQUEST)) == 0,
          "a close request was changed while the kernel had it");
    if (!Close->Default) {
        Close->Copy.EndpointHandle->Owner = NULL;
    }
    InDriver = TRUE;
    Close->Copy.CompletionRoutine.Entry(Close->Request, STATUS_SUCCESS);
    InDriver = FALSE;
}

/*
 * Ends Count closes together, as the kernel does. Those of default endpoints come first, each
 * with its transfers. Then the transfers of all others end, and then these closes, the last one
 * first.
 */
static void EndCloses(ULONG First, ULONG Count) {
    CLOSE Ended[CLOSES_MAX];
    ULONG Index;

    memcpy(Ended, &Closes[First], Count * sizeof(CLOSE));
    for (Index = 0; Index < Count; Index++) {
        if (Ended[Index].Default) {
            CancelRuns(&Ended[Index]);
            EndClose(&Ended[Index]);
        }
    }
    for (Index = 0; Index < Count; Index++) {
        if (!Ended[Index].Default) {
            CancelRuns(&Ended[Index]);
        }
    }
    for (Index = Count; Index-- != 0;) {
        if (!Ended[Index].Default) {
            EndClose(&Ended[Index]);
        }
    }
}

/* `Copy` is what the kernel read when it took the call, which can be asked for again since. */
static void CallDeferred(PKDPC Call, KDPC Copy) {
    CHECK(Copy.TargetNumber == 3, "a call on another hardware thread than the other routines");
    InDriver = TRUE;
    Copy.DeferredRoutine(Call, Copy.DeferredContext, Copy.SystemArgument1, Copy.SystemArgument2);
    InDriver = FALSE;
    CHECK(LocksHeld == 0, "a routine returned with a lock");
}

/* The timer expires, and leaves the list. */
static void MakeDue(ULONG Index) {
    CHECK(DueCount < CALLS_MAX, "a sequence with too many calls");
    if (Time < Timers[Index].Due) {
        Time = Timers[Index].Due;
    }
    DueCalls[DueCount++] = Timers[Index].Call;
    memmove(&Timers[Index], &Timers[Index + 1], (--TimerCount - Index) * sizeof(TIMER));
}

static void CallDue(ULONG Index) {
    PKDPC Call = DueCalls[Index];

    memmove(&DueCalls[Index], &DueCalls[Index + 1], (--DueCount - Index) * sizeof(PKDPC));
    CallDeferred(Call, *Call);
}

/* A call leaves the queue before its routine runs, so that can ask for it again. */
static void CallQueued(void) {
    KIRQL Level = KfAcquireSpinLock(&QueueLock);
    PKDPC Call = Queue[0];
    KDPC Copy = *Call;

    memmove(&Queue[0], &Queue[1], --QueueCount * sizeof(PKDPC));
    KfReleaseSpinLock(&QueueLock, Level);
    CallDeferred(Call, Copy);
}

/* Offers the interfaces of a device one after the other. */
static void PlugIn(ULONG Port, const INTERFACE *const *Interfaces, ULONG Count) {
    USB_DEVICE_DESCRIPTOR Device = {0};
    ULONG Number, Index;

    Device.idVendor = USB_FIELD16(0x1209);
    Device.idProduct = USB_FIELD16(0x0001);
    for (Number = 0; Number < Count; Number++) {
        const INTERFACE *Offered = Interfaces[Number];
        USB_INTERFACE_DESCRIPTOR Interface = {0};
        LOGICAL Claimed = FALSE;
        ULONG Asked;
        NODE *Node;

        Interface.bInterfaceNumber = Number;
        Interface.bNumEndpoints = Offered->EndpointCount;
        Interface.bInterfaceClass = Offered->Class;
        Interface.bInterfaceProtocol = Offered->Protocol;
        for (Asked = 0; Asked < DriverCount; Asked++) {
            InDriver = TRUE;
            Claimed = Drivers[Asked]->SupportsDevice.Entry(&Interface, &Device, Drivers[Asked]);
            InDriver = FALSE;
            if (Claimed) {
                break;
            }
        }
        if (!Claimed) {
            Event("port %u: interface %u is not claimed", Port, Number);
            continue;
        }

        CHECK(NodeCount < NODES_MAX, "a sequence with too many devices");
        Node = calloc(1, sizeof(NODE));
        CHECK(Node != NULL, "no memory");
        Nodes[NodeCount++] = Node;
        Node->Driver = Drivers[Asked];
        Node->Plugged = TRUE;
        Node->Port = Port;
        Node->Interface = Offered;
        Node->Default = &Defaults[Port];
        for (Index = 0; Index < Offered->EndpointCount; Index++) {
            Node->Descriptors[Index].bEndpointAddress = Offered->Endpoints[Index].Address;
            Node->Descriptors[Index].bmAttributes = Offered->Endpoints[Index].Type;
            Node->Descriptors[Index].wMaxPacketSize =
                USB_FIELD16(Offered->Endpoints[Index].PacketSize);
            Node->Descriptors[Index].bInterval = Offered->Endpoints[Index].Interval;
        }
        Event("port %u: AddDevice, interface %u", Port, Number);
        Answers = 0;
        InDriver = TRUE;
        Node->Driver->AddDevice.Entry(&Node->Node);
        InDriver = FALSE;
        CHECK(Answers == 1, "AddDevice returned after %u answers", Answers);
    }
}

static void PlugInOne(ULONG Port, const INTERFACE *Interface) { PlugIn(Port, &Interface, 1); }

static void PlugInThree(ULONG Port) {
    const INTERFACE *Interfaces[] = {&Gamepad, &Keyboard, &SecondGamepad};

    PlugIn(Port, Interfaces, 3);
}

static BOOL IsPlugged(ULONG Port) {
    ULONG Index;

    for (Index = 0; Index < NodeCount; Index++) {
        if (Nodes[Index]->Port == Port && Nodes[Index]->Plugged) {
            return TRUE;
        }
    }
    return FALSE;
}

/* The kernel marks all interfaces and then calls the driver for each. */
static void Unplug(ULONG Port) {
    ULONG Index;

    Event("port %u: unplugged", Port, 0);
    for (Index = 0; Index < NodeCount; Index++) {
        if (Nodes[Index]->Port == Port) {
            Nodes[Index]->Plugged = FALSE;
        }
    }
    for (Index = 0; Index < NodeCount; Index++) {
        if (Nodes[Index]->Port == Port && Nodes[Index]->Phase == SERVED) {
            Nodes[Index]->Phase = REMOVING;
            InDriver = TRUE;
            Nodes[Index]->Driver->RemoveDevice.Entry(&Nodes[Index]->Node);
            InDriver = FALSE;
        }
    }
}

static BOOL IsRemoving(ULONG Port) {
    ULONG Index;

    for (Index = 0; Index < NodeCount; Index++) {
        if (Nodes[Index]->Port == Port && Nodes[Index]->Phase == REMOVING) {
            return TRUE;
        }
    }
    return FALSE;
}

/* Calls the drivers again for the interfaces that they did not give back yet. */
static void RemoveAgain(ULONG Port) {
    ULONG Index;

    Event("port %u: removed again", Port, 0);
    for (Index = 0; Index < NodeCount; Index++) {
        if (Nodes[Index]->Port == Port && Nodes[Index]->Phase == REMOVING) {
            InDriver = TRUE;
            Nodes[Index]->Driver->RemoveDevice.Entry(&Nodes[Index]->Node);
            InDriver = FALSE;
        }
    }
}

/* Takes out all devices and lets the kernel finish. */
static void Finish(void) {
    ULONG Index;
    size_t Byte;

    for (Index = 0; Index <= DEVICES; Index++) {
        if (IsPlugged(Index)) {
            Unplug(Index);
        }
    }
    while (CloseCount != 0) {
        EndCloses(0, CloseCount);
    }
    CHECK(RunCount == 0, "a transfer runs without an endpoint");
    CHECK(TimerCount == 0, "a timer runs after the end of its device");
    while (DueCount != 0) {
        CallDue(0);
    }
    while (SimulationQueued() != 0) {
        CallQueued();
    }
    for (Index = 0; Index < ENDPOINTS_MAX; Index++) {
        CHECK(Endpoints[Index].Owner == NULL, "an endpoint was never closed");
    }
    for (Index = 0; Index < NodeCount; Index++) {
        CHECK(Nodes[Index]->Phase == RETIRED, "the kernel never got a removed device back");
        for (Byte = 0; Byte < sizeof(USBD_DEVICE_NODE); Byte++) {
            CHECK(((PUCHAR)&Nodes[Index]->Node)[Byte] == GONE,
                  "a device was written after the kernel got it back");
        }
        free(Nodes[Index]);
    }
    NodeCount = 0;
}

/* A step that the kernel can make. */
typedef enum _STEP {
    PLUG_IN,
    PLUG_IN_THREE,
    PLUG_IN_FAILING,
    UNPLUG,
    REMOVE_AGAIN,
    END,
    END_SHORT,
    END_MISCOUNTED,
    FAIL,
    CLOSE_ONE,
    CLOSE_ALL,
    TIMER_EXPIRES,
    TIMER_IS_DUE,
    CALL_DUE,
    CALL_QUEUED,
    REQUEST,
} STEP;

typedef struct _MOVE {
    STEP Step;
    ULONG Index;
} MOVE;

static ULONG AddMove(MOVE *Moves, ULONG Count, STEP Step, ULONG Index) {
    CHECK(Count < MOVES_MAX, "a sequence with too many moves");
    Moves[Count].Step = Step;
    Moves[Count].Index = Index;
    return Count + 1;
}

static ULONG FindMoves(MOVE *Moves) {
    ULONG Count = 0;
    ULONG Index;

    for (Index = 0; Index < 2; Index++) {
        if (IsPlugged(Index)) {
            Count = AddMove(Moves, Count, UNPLUG, Index);
        } else {
            Count = AddMove(Moves, Count, PLUG_IN, Index);
            Count = AddMove(Moves, Count, PLUG_IN_THREE, Index);
            Count = AddMove(Moves, Count, PLUG_IN_FAILING, Index);
        }
        if (ODD_KERNEL && IsRemoving(Index)) {
            Count = AddMove(Moves, Count, REMOVE_AGAIN, Index);
        }
    }
    for (Index = 0; Index < RunCount; Index++) {
        const USBD_ASYNC_TRANSFER *Transfer = &Runs[Index].Copy.Transfer;

        if (Transfer->EndpointHandle->Halted) {
            continue;
        }
        Count = AddMove(Moves, Count, END, Index);
        Count = AddMove(Moves, Count, FAIL, Index);
        if (Transfer->AllowShortTransfer && Transfer->TransferLength != 0) {
            Count = AddMove(Moves, Count, END_SHORT, Index);
            if (ODD_KERNEL) {
                Count = AddMove(Moves, Count, END_MISCOUNTED, Index);
            }
        }
    }
    for (Index = 0; Index < CloseCount; Index++) {
        Count = AddMove(Moves, Count, CLOSE_ONE, Index);
    }
    if (CloseCount > 1) {
        Count = AddMove(Moves, Count, CLOSE_ALL, 0);
    }
    for (Index = 0; Index < TimerCount; Index++) {
        Count = AddMove(Moves, Count, TIMER_EXPIRES, Index);
        Count = AddMove(Moves, Count, TIMER_IS_DUE, Index);
    }
    for (Index = 0; Index < DueCount; Index++) {
        Count = AddMove(Moves, Count, CALL_DUE, Index);
    }
    if (SimulationQueued() != 0) {
        Count = AddMove(Moves, Count, CALL_QUEUED, 0);
    }
    for (Index = 0; Index < SimulationRequests(); Index++) {
        Count = AddMove(Moves, Count, REQUEST, Index);
    }
    return Count;
}

static void Make(MOVE Move) {
    ULONG Length = Move.Step >= END && Move.Step <= FAIL
                       ? Runs[Move.Index].Copy.Transfer.TransferLength
                       : 0;

    switch (Move.Step) {
    case PLUG_IN:
        PlugInOne(Move.Index, &Gamepad);
        break;
    case PLUG_IN_THREE:
        PlugInThree(Move.Index);
        break;
    case PLUG_IN_FAILING:
        OpenFails = TRUE;
        PlugInOne(Move.Index, &Gamepad);
        OpenFails = FALSE;
        break;
    case UNPLUG:
        Unplug(Move.Index);
        break;
    case REMOVE_AGAIN:
        RemoveAgain(Move.Index);
        break;
    case END:
        Event("transfer %u ends after %u bytes", Move.Index, Length);
        EndRun(Move.Index, STATUS_SUCCESS, Length);
        break;
    case END_SHORT:
        Event("transfer %u ends after %u bytes", Move.Index, Length - 1);
        EndRun(Move.Index, STATUS_SUCCESS, Length - 1);
        break;
    case END_MISCOUNTED:
        Event("transfer %u ends after %u bytes and counts more", Move.Index, Length);
        EndRunCounting(Move.Index, STATUS_SUCCESS, Length, Length + 8);
        break;
    case FAIL:
        Event("transfer %u fails after %u bytes", Move.Index, Length / 2);
        EndRun(Move.Index, STATUS_UNSUCCESSFUL, Length / 2);
        break;
    case CLOSE_ONE:
        Event("close %u ends", Move.Index, 0);
        EndCloses(Move.Index, 1);
        break;
    case CLOSE_ALL:
        Event("all closes end", 0, 0);
        EndCloses(0, CloseCount);
        break;
    case TIMER_EXPIRES:
        SimulationExpire(Move.Index);
        break;
    case TIMER_IS_DUE:
        SimulationExpireLater(Move.Index);
        break;
    case CALL_DUE:
        SimulationCallDue(Move.Index);
        break;
    case CALL_QUEUED:
        SimulationCallQueued();
        break;
    case REQUEST:
        Event("request %u of another thread", Move.Index, 0);
        SimulationRequest(Move.Index);
        break;
    }
}

void SimulationPlugIn(void) { PlugInOne(0, &Gamepad); }

void SimulationUnplug(void) { Unplug(0); }

void SimulationEndTransfer(unsigned Index, unsigned Length) {
    CHECK(Index < RunCount && Length <= Runs[Index].Copy.Transfer.TransferLength,
          "no transfer %u of %u bytes", Index, Length);
    EndRun(Index, STATUS_SUCCESS, Length);
}

void SimulationFailTransfer(unsigned Index) {
    CHECK(Index < RunCount, "no transfer %u", Index);
    EndRun(Index, STATUS_UNSUCCESSFUL, 0);
}

unsigned SimulationTransfers(void) { return RunCount; }

const unsigned char *SimulationSent(unsigned Index, unsigned *Length) {
    CHECK(Index < RunCount && !Runs[Index].Input, "no transfer %u to the device", Index);
    *Length = Runs[Index].Copy.Transfer.TransferLength;
    return Runs[Index].Copy.Transfer.TransferBuffer;
}

unsigned long long SimulationTime(void) { return Time; }

unsigned SimulationTimers(void) { return TimerCount; }

void SimulationExpire(unsigned Index) {
    Event("timer %u expires", Index, 0);
    MakeDue(Index);
    CallDue(DueCount - 1);
}

void SimulationExpireLater(unsigned Index) {
    Event("timer %u expires, and is called later", Index, 0);
    MakeDue(Index);
}

void SimulationCallDue(unsigned Index) {
    Event("the call %u of a timer comes", Index, 0);
    CallDue(Index);
}

unsigned SimulationQueued(void) {
    KIRQL Level = KfAcquireSpinLock(&QueueLock);
    unsigned Count = QueueCount;

    KfReleaseSpinLock(&QueueLock, Level);
    return Count;
}

void SimulationCallQueued(void) {
    Event("the queued call comes", 0, 0);
    CallQueued();
}

unsigned SimulationThreads(void) {
    return ThreadCount;
}

unsigned SimulationThreadFlags(unsigned Index) {
    return Threads[Index].Flags;
}

void SimulationRunThread(unsigned Index) {
    Threads[Index].Routine(NULL);
}

void SimulationCheckUnlocked(void) {
    CHECK(LocksHeld == 0, "code of the driver runs with a lock");
}

void SimulationEndCloses(void) { EndCloses(0, CloseCount); }

unsigned SimulationEndpoints(void) {
    unsigned Count = 0;
    ULONG Index;

    for (Index = 0; Index < ENDPOINTS_MAX; Index++) {
        Count += Endpoints[Index].Owner != NULL;
    }
    return Count;
}

void SimulationFinish(void) { Finish(); }

void SimulationCheckRoom(unsigned Count) {
    ULONG Port;

    EventCount = 0;
    for (Port = 0; Port < Count; Port++) {
        PlugInOne(Port, &Gamepad);
        CHECK(IsPlugged(Port), "no room for device %u of %u", Port + 1, Count);
    }
    PlugInOne(Count, &Gamepad);
    CHECK(!IsPlugged(Count), "a device was claimed without room for it");
    Finish();
}

static void CheckRoom(void) {
    SimulationCheckRoom(DEVICES);
    SimulationReset();
}

/* A device without an interface, for which the kernel asks too. */
static void CheckNoInterface(void) {
    USB_DEVICE_DESCRIPTOR Device = {0};
    ULONG Asked;

    for (Asked = 0; Asked < DriverCount; Asked++) {
        LOGICAL Claimed;

        InDriver = TRUE;
        Claimed = Drivers[Asked]->SupportsDevice.Entry(NULL, &Device, Drivers[Asked]);
        InDriver = FALSE;
        CHECK(!Claimed, "the driver claims a device without an interface");
    }
}

/* Packets without bytes stop the kernel, and packets of 2 KiB need such buffers. */
static void CheckOddDevices(void) {
    const INTERFACE *Interfaces[] = {&NoInput, &EmptyPackets, &LongPackets};
    ULONG Index;

    for (Index = 0; Index < 3; Index++) {
        EventCount = 0;
        PlugInOne(0, Interfaces[Index]);
        Finish();
        SimulationReset();
    }
}

/* Prints what the driver prints when one thing after the other happens. */
static void PrintOutput(void) {
    Prints = TRUE;

    printf("a read ends, a short one too, and the device is removed while one runs\n");
    PlugInOne(0, &Gamepad);
    if (RunCount != 0) {
        EndRun(0, STATUS_SUCCESS, Runs[0].Copy.Transfer.TransferLength);
    }
    if (RunCount != 0) {
        EndRun(0, STATUS_SUCCESS, Runs[0].Copy.Transfer.TransferLength - 2);
    }
    Finish();

    printf("a read ends after the removal\n");
    PlugInOne(0, &Gamepad);
    Unplug(0);
    if (RunCount != 0) {
        EndRun(0, STATUS_SUCCESS, Runs[0].Copy.Transfer.TransferLength);
    }
    Finish();

    printf("a read fails\n");
    PlugInOne(0, &Gamepad);
    if (RunCount != 0) {
        EndRun(0, STATUS_UNSUCCESSFUL, 0);
    }
    Finish();

    printf("an endpoint cannot be opened\n");
    OpenFails = TRUE;
    PlugInOne(0, &Gamepad);
    OpenFails = FALSE;
    Finish();

    printf("a device has three interfaces\n");
    PlugInThree(0);
    if (RunCount != 0) {
        EndRun(RunCount - 1, STATUS_SUCCESS, Runs[RunCount - 1].Copy.Transfer.TransferLength);
    }
    Finish();

    Prints = FALSE;
    SimulationReset();
}

/* Every sequence of STEPS steps, each from the state that Finish leaves. */
static unsigned long RunSequences(void) {
    unsigned long Sequences = 0;
    MOVE Moves[MOVES_MAX];
    int Step;

    Exploring = TRUE;
    do {
        Place = 0;
        EventCount = 0;
        for (Step = 0; Step < STEPS; Step++) {
            ULONG Count = FindMoves(Moves);

            Make(Moves[SimulationChoose(Count)]);
        }
        Finish();
        SimulationReset();
        Sequences++;

        ChoiceCount = Place;
        while (ChoiceCount != 0 && ++Choices[ChoiceCount - 1] == Counts[ChoiceCount - 1]) {
            ChoiceCount--;
        }
    } while (ChoiceCount != 0);
    Exploring = FALSE;
    return Sequences;
}

int main(void) {
    unsigned long Sequences;
    ULONG Allocations = 0;

    printf("the module loads\n");
    /* With memory for only some of its drivers a module does not load and leaves nothing behind. */
    while (AllocationsLeft = Allocations, !DllMain(SIMULATION_MODULE, DLL_PROCESS_ATTACH, NULL)) {
        CHECK(DriverCount == 0 && AllocationCount == 0 && ThreadCount == 0,
              "a module that did not load left something behind");
        CHECK(Allocations++ < ALLOCATIONS_MAX, "the module does not load");
    }
    CHECK(Allocations != 0, "the module loaded without memory");
    CHECK(DriverCount != 0, "the module loaded without a driver");
    CHECK(HandleCount == 0, "the module keeps the handle of a thread");

    CheckNoInterface();
    CheckRoom();
    CheckOddDevices();
    PrintOutput();
    SimulationCases();
    CheckRoom();
    Sequences = RunSequences();
    CheckRoom();
    CHECK(DllMain(SIMULATION_MODULE, DLL_PROCESS_DETACH, NULL), "the module lets itself be unloaded");
    fprintf(stderr, "%lu sequences of %d steps\n", Sequences, STEPS);
    return 0;
}

/* Starts none: SimulationRunThread runs it. */
NTSTATUS ExCreateThread(HANDLE *Handle, SIZE_T StackSize, HANDLE *Id, PKSYSTEM_ROUTINE System,
                        PKSTART_ROUTINE Routine, PVOID Context, ULONG Flags) {
    (void)StackSize;
    (void)Id;
    CHECK((Flags & EX_CREATE_FLAG_SYSTEM) != 0, "a thread of a module that ends with the title");
    CHECK(System == NULL && Context == NULL, "a thread that the simulation does not run");
    CHECK(ThreadCount < THREADS_MAX, "a module with too many threads");
    Threads[ThreadCount].Routine = Routine;
    Threads[ThreadCount++].Flags = Flags;
    HandleCount++;
    *Handle = &Threads[ThreadCount - 1];
    return STATUS_SUCCESS;
}

NTSTATUS NtClose(HANDLE Handle) {
    CHECK(Handle != NULL && HandleCount != 0, "a close of no handle");
    HandleCount--;
    return STATUS_SUCCESS;
}

VOID DbgPrint(const char *Format, ...) {
    va_list Arguments;

    /* What the module prints when it loads is of interest too. */
    if (Prints || DriverCount == 0) {
        va_start(Arguments, Format);
        vprintf(Format, Arguments);
        va_end(Arguments);
    }
}

PVOID MmAllocatePhysicalMemory(LONG MemoryRegionType, SIZE_T NumberOfBytes, ULONG Protect) {
    PUCHAR Base;

    CHECK(!InDriver, "an allocation at DISPATCH_LEVEL");
    CHECK(MemoryRegionType == MM_SYSTEM_REGION && Protect == PAGE_READWRITE,
          "an allocation with a wrong region or protection");
    if (AllocationsLeft == 0) {
        return NULL;
    }
    AllocationsLeft--;
    CHECK(AllocationCount < ALLOCATIONS_MAX, "too many allocations");
    Base = malloc(NumberOfBytes);
    CHECK(Base != NULL, "no memory");
    Allocations[AllocationCount].Base = Base;
    Allocations[AllocationCount++].Size = NumberOfBytes;
    return Base;
}

VOID MmFreePhysicalMemory(LONG MemoryRegionType, PVOID BaseAddress) {
    ULONG Index = 0;

    CHECK(MemoryRegionType == MM_SYSTEM_REGION && DriverCount == 0,
          "a wrong release of physical memory");
    while (Index < AllocationCount && Allocations[Index].Base != BaseAddress) {
        Index++;
    }
    CHECK(Index < AllocationCount, "a release of memory that is not allocated");
    free(BaseAddress);
    Allocations[Index] = Allocations[--AllocationCount];
}

VOID KeInitializeDpc(PKDPC Dpc, PKDEFERRED_ROUTINE DeferredRoutine, PVOID DeferredContext) {
    KIRQL Level = KfAcquireSpinLock(&QueueLock);
    ULONG Index;

    for (Index = 0; Index < QueueCount; Index++) {
        CHECK(Queue[Index] != Dpc, "a call was initialized while the kernel had it");
    }
    KfReleaseSpinLock(&QueueLock, Level);
    for (Index = 0; Index < DueCount; Index++) {
        CHECK(DueCalls[Index] != Dpc, "a call was initialized while the kernel had it");
    }
    memset(Dpc, 0, sizeof(*Dpc));
    Dpc->Type = 0x13;
    Dpc->DeferredRoutine = DeferredRoutine;
    Dpc->DeferredContext = DeferredContext;
}

LOGICAL KeInsertQueueDpc(PKDPC Dpc, PVOID SystemArgument1, PVOID SystemArgument2) {
    KIRQL Level = KfAcquireSpinLock(&QueueLock);
    LOGICAL New = TRUE;
    ULONG Index;

    CHECK(Dpc->DeferredRoutine != NULL, "a call that is not initialized");
    for (Index = 0; Index < QueueCount; Index++) {
        New &= Queue[Index] != Dpc;
    }
    if (New) {
        CHECK(QueueCount < CALLS_MAX, "a sequence with too many calls");
        Dpc->SystemArgument1 = SystemArgument1;
        Dpc->SystemArgument2 = SystemArgument2;
        Queue[QueueCount++] = Dpc;
    }
    KfReleaseSpinLock(&QueueLock, Level);
    return New;
}

VOID KeInitializeTimerEx(PKTIMER Timer, TIMER_TYPE Type, KPROCESS_TYPE ProcessType) {
    CHECK(!InDriver && Type == NotificationTimer && ProcessType == PROCESS_TYPE_SYSTEM,
          "a timer that is not one of the system, or that is initialized while it is used");
    memset(Timer, 0, sizeof(*Timer));
    Timer->Header.Type = 8;
}

static BOOL RemoveTimer(PKTIMER Timer) {
    ULONG Index;

    CHECK(InDriver && Timer->Header.Type == 8, "a timer that is not initialized");
    for (Index = 0; Index < TimerCount; Index++) {
        if (Timers[Index].Timer == Timer) {
            memmove(&Timers[Index], &Timers[Index + 1], (--TimerCount - Index) * sizeof(TIMER));
            return TRUE;
        }
    }
    return FALSE;
}

BOOLEAN KeSetTimerEx(PKTIMER Timer, LONGLONG DueTime, LONG Period, PKDPC Dpc) {
    BOOL Set = RemoveTimer(Timer);

    CHECK(DueTime < 0 && Period == 0, "a time that is not from now on");
    CHECK(Dpc->DeferredRoutine != NULL, "a call that is not initialized");
    CHECK(TimerCount < TIMERS_MAX, "a sequence with too many timers");
    Timers[TimerCount].Timer = Timer;
    Timers[TimerCount].Call = Dpc;
    Timers[TimerCount++].Due = Time - DueTime;
    return Set;
}

BOOLEAN KeCancelTimer(PKTIMER Timer) { return RemoveTimer(Timer); }

ULONGLONG KeQueryInterruptTime(VOID) { return Time; }

KIRQL KfAcquireSpinLock(PKSPIN_LOCK SpinLock) {
    while (__atomic_exchange_n(SpinLock, 1, __ATOMIC_ACQUIRE) != 0) {
    }
    LocksHeld++;
    return 0;
}

VOID KfReleaseSpinLock(PKSPIN_LOCK SpinLock, KIRQL OldIrql) {
    (void)OldIrql;
    LocksHeld--;
    __atomic_store_n(SpinLock, 0, __ATOMIC_RELEASE);
}

VOID UsbdRegisterDriverObject(PUSBD_DRIVER_OBJECT DriverObject) {
    ULONG Index;

    for (Index = 0; Index < DriverCount; Index++) {
        CHECK(Drivers[Index] != DriverObject, "a driver was registered twice");
    }
    CHECK(DriverCount < DRIVERS_MAX, "too many drivers");
    CHECK(DriverObject->ListEntry.Flink == NULL && DriverObject->ListEntry.Blink == NULL &&
              DriverObject->SupportsDevice.Entry != NULL && DriverObject->AddDevice.Entry != NULL &&
              DriverObject->RemoveDevice.Entry != NULL,
          "an incomplete driver object");
    Drivers[DriverCount++] = DriverObject;
}

VOID UsbdAddDeviceComplete(PUSBD_DEVICE_NODE Device, NTSTATUS Status) {
    NODE *Node = UseNode(Device, "UsbdAddDeviceComplete");
    ULONG Index;

    CHECK(Node->Phase == OFFERED, "a second answer to an offer");
    Answers++;
    memset(Node->Descriptors, GONE, sizeof(Node->Descriptors));
    if (NT_SUCCESS(Status)) {
        Event("    served", 0, 0);
        Node->Phase = SERVED;
        return;
    }
    Event("    refused", 0, 0);
    for (Index = 0; Index < ENDPOINTS_MAX; Index++) {
        CHECK(Endpoints[Index].Owner != Node,
              "a device was refused with an endpoint, which the kernel still closes");
    }
    Retire(Node);
}

VOID UsbdRemoveDeviceComplete(PUSBD_DEVICE_NODE Device) {
    NODE *Node = UseNode(Device, "UsbdRemoveDeviceComplete");
    ULONG Index;

    CHECK(Node->Phase == REMOVING, "UsbdRemoveDeviceComplete without RemoveDevice");
    for (Index = 0; Index < ENDPOINTS_MAX; Index++) {
        CHECK(Endpoints[Index].Owner != Node, "a removed device still has an endpoint");
    }
    for (Index = 0; Index < RunCount; Index++) {
        CHECK(Runs[Index].Owner != Node, "a removed device still has a transfer");
    }
    for (Index = 0; Index < CloseCount; Index++) {
        CHECK(Closes[Index].Owner != Node, "a removed device still has a close request");
    }
    Event("    given back", 0, 0);
    Retire(Node);
}

PUSB_DEVICE_DESCRIPTOR UsbdGetDeviceDescriptor(PUSBD_DEVICE_NODE Device) {
    static USB_DEVICE_DESCRIPTOR Descriptor;

    CHECK(UseNode(Device, "UsbdGetDeviceDescriptor")->Phase == OFFERED,
          "UsbdGetDeviceDescriptor after the answer");
    return &Descriptor;
}

PUSB_ENDPOINT_DESCRIPTOR UsbdGetEndpointDescriptor(PUSBD_DEVICE_NODE Device, ULONG Index,
                                                   ULONG TransferType, ULONG Direction) {
    NODE *Node = UseNode(Device, "UsbdGetEndpointDescriptor");
    ULONG Endpoint;

    CHECK(Node->Phase == OFFERED, "UsbdGetEndpointDescriptor after the answer");
    for (Endpoint = 0; Endpoint < Node->Interface->EndpointCount; Endpoint++) {
        PUSB_ENDPOINT_DESCRIPTOR Descriptor = &Node->Descriptors[Endpoint];

        if (Descriptor->bmAttributes == TransferType &&
            (ULONG)(Descriptor->bEndpointAddress >> 7) == Direction && Index-- == 0) {
            return Descriptor;
        }
    }
    return NULL;
}

NTSTATUS UsbdOpenDefaultEndpoint(PUSBD_DEVICE_NODE Device, PUSBD_ENDPOINT *Endpoint) {
    NODE *Node = UseNode(Device, "UsbdOpenDefaultEndpoint");

    CHECK(Node->Plugged, "UsbdOpenDefaultEndpoint for a removed device");
    *Endpoint = Node->Default;
    return STATUS_SUCCESS;
}

NTSTATUS UsbdOpenEndpoint(PUSBD_DEVICE_NODE Device, ULONG TransferType, ULONG EndpointAddress,
                          ULONG MaximumPacketSize, ULONG Interval, PUSBD_ENDPOINT *Endpoint) {
    NODE *Node = UseNode(Device, "UsbdOpenEndpoint");
    BOOL Known = FALSE;
    ULONG Index;

    CHECK(Node->Plugged, "UsbdOpenEndpoint for a removed device");
    CHECK(MaximumPacketSize != 0, "an endpoint with packets of 0 bytes stops the kernel");
    CHECK(TransferType == BULK || TransferType == INTERRUPT,
          "the transfers of a driver would run on an endpoint of another type");
    for (Index = 0; Index < Node->Interface->EndpointCount; Index++) {
        Known |= Node->Interface->Endpoints[Index].Address == EndpointAddress &&
                 Node->Interface->Endpoints[Index].Type == TransferType &&
                 Node->Interface->Endpoints[Index].PacketSize == MaximumPacketSize &&
                 Node->Interface->Endpoints[Index].Interval == Interval;
    }
    CHECK(Known, "UsbdOpenEndpoint: not an endpoint of the device");
    *Endpoint = NULL;
    if (OpenFails) {
        return OPEN_FAILURE;
    }
    for (Index = 0; Index < ENDPOINTS_MAX; Index++) {
        if (Endpoints[Index].Owner == NULL) {
            Endpoints[Index].Owner = Node;
            Endpoints[Index].Address = EndpointAddress;
            Endpoints[Index].Halted = FALSE;
            *Endpoint = &Endpoints[Index];
            return STATUS_SUCCESS;
        }
    }
    SimulationFail("a sequence with too many endpoints");
}

VOID UsbdResetEndpoint(PUSBD_DEVICE_NODE Device, PUSBD_ENDPOINT Endpoint) {
    NODE *Node = UseNode(Device, "UsbdResetEndpoint");

    CHECK(Node->Plugged, "UsbdResetEndpoint for a removed device");
    UseEndpoint(Node, Endpoint, "UsbdResetEndpoint")->Halted = FALSE;
}

VOID UsbdQueueAsyncTransfer(PUSBD_DEVICE_NODE Device, PUSBD_ASYNC_TRANSFER Request) {
    NODE *Node = UseNode(Device, "UsbdQueueAsyncTransfer");
    PUSBD_ENDPOINT Endpoint = UseEndpoint(Node, Request->EndpointHandle, "UsbdQueueAsyncTransfer");
    PUCHAR Buffer = Request->TransferBuffer;
    ULONG Length = Request->TransferLength;
    BOOL Reachable = Buffer == NULL;
    RUN *Run = &Runs[RunCount];
    ULONG Index;

    CHECK(RunCount < RUNS_MAX, "a sequence with too many transfers");
    CHECK(Node->Plugged, "a transfer for a removed device");
    CHECK(Request->CompletionRoutine.Entry != NULL, "a transfer without a completion routine");
    memset(Run, 0, sizeof(*Run));
    Run->Request = Request;
    Run->Copy.Transfer = *Request;
    Run->Owner = Node;
    if (Endpoint == Node->Default) {
        const USB_CONTROL_SETUP_PACKET *Setup = &((PUSBD_CONTROL_TRANSFER)Request)->SetupPacket;

        CHECK(USB_FIELD16(Setup->Length) == Length && (Buffer == NULL) == (Length == 0),
              "a request with a wrong length");
        CHECK(((SIZE_T)Buffer & PAGE_OFFSET) + Length <= REQUEST_END,
              "a request with more data than one descriptor holds");
        Run->Input = (Setup->RequestType & DIRECTION_IN) != 0;
    } else {
        CHECK(Buffer != NULL && Length != 0, "a transfer without data never ends");
        Run->Input = (Endpoint->Address & DIRECTION_IN) != 0;
    }
    for (Index = 0; Index < AllocationCount; Index++) {
        Reachable |= Buffer >= Allocations[Index].Base &&
                     Buffer + Length <= Allocations[Index].Base + Allocations[Index].Size;
    }
    CHECK(Reachable, "the controller cannot reach the buffer");
    for (Index = 0; Index < RunCount; Index++) {
        const USBD_ASYNC_TRANSFER *Other = &Runs[Index].Copy.Transfer;
        PUCHAR OtherBuffer = Other->TransferBuffer;

        CHECK(Runs[Index].Request != Request, "a transfer was started while it ran");
        CHECK(Buffer == NULL || OtherBuffer == NULL || Buffer + Length <= OtherBuffer ||
                  OtherBuffer + Other->TransferLength <= Buffer,
              "two transfers with one buffer");
    }
    if (Run->Input && Buffer != NULL) {
        memset(Buffer, UNTOUCHED, Length);
    }
    RunCount++;
}

static void QueueClose(NODE *Node, PUSBD_ASYNC_REQUEST Request, BOOL Default) {
    ULONG Index;

    CHECK(CloseCount < CLOSES_MAX, "a sequence with too many close requests");
    CHECK(Request->CompletionRoutine.Entry != NULL, "a close without a completion routine");
    for (Index = 0; Index < CloseCount; Index++) {
        CHECK(Closes[Index].Request != Request, "a close request is used twice");
    }
    Closes[CloseCount].Request = Request;
    Closes[CloseCount].Copy = *Request;
    Closes[CloseCount].Owner = Node;
    Closes[CloseCount++].Default = Default;
}

VOID UsbdQueueCloseDefaultEndpoint(PUSBD_DEVICE_NODE Device, PUSBD_ASYNC_REQUEST Request) {
    NODE *Node = UseNode(Device, "UsbdQueueCloseDefaultEndpoint");

    CHECK(Request->EndpointHandle == Node->Default,
          "UsbdQueueCloseDefaultEndpoint for another endpoint");
    UseEndpoint(Node, Request->EndpointHandle, "UsbdQueueCloseDefaultEndpoint");
    QueueClose(Node, Request, TRUE);
}

VOID UsbdQueueCloseEndpoint(PUSBD_DEVICE_NODE Device, PUSBD_ASYNC_REQUEST Request) {
    NODE *Node = UseNode(Device, "UsbdQueueCloseEndpoint");

    CHECK(Request->EndpointHandle != Node->Default, "UsbdQueueCloseEndpoint for the default one");
    UseEndpoint(Node, Request->EndpointHandle, "UsbdQueueCloseEndpoint");
    QueueClose(Node, Request, FALSE);
}
