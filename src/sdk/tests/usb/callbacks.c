/*
 * What <xbox360/callback.h> takes into a field for a routine, and what it refuses: in C and C++ for
 * the 32-bit code of the console, and in C++ for the computer, which has no console-errors.
 */

#include <xbox360/callback.h>
#include <xbox360/xboxkrnl.h>
#include <xbox360/xboxkrnl/usbd.h>

XBOX360_ENTRY_TYPE(STEP_ENTRY, VOID, PVOID Context);

typedef struct _STEPS {
    ULONG Count;
    STEP_ENTRY First;
} STEPS;

static VOID Walk(PVOID Context) { (void)Context; }
XBOX360_CALLBACK(Walk);
XBOX360_CALLBACK_AS(Walk, Named);

static ULONG Other(ULONG Value) { return Value; }
XBOX360_CALLBACK(Other);

static VOID HasNoCallbackEntry(PVOID Context) { (void)Context; }

static STEPS Good = {.Count = 1, .First = XBOX360_ENTRY(Walk)};
static STEPS GoodByName = {.Count = 1, .First = XBOX360_ENTRY_AS(Walk, Named)};
static STEPS GoodByPlace = {1, XBOX360_ENTRY(Walk)};
static STEP_ENTRY GoodTable[] = {XBOX360_ENTRY(Walk), XBOX360_ENTRY(Walk)};
static STEPS Empty;

static STEPS Plain = {.Count = 1, .First = Walk};                             // expected-error {{XBOX360_USE_XBOX360_ENTRY}}
static STEPS Address = {.Count = 1, .First = &Walk};                          // expected-error {{XBOX360_USE_XBOX360_ENTRY}}
static STEPS Braces = {.Count = 1, .First = {Walk}};                          // expected-error {{XBOX360_USE_XBOX360_ENTRY}}
static STEPS ByPlace = {1, Walk};                                             // expected-error {{XBOX360_USE_XBOX360_ENTRY}}
static STEPS WithoutEntry = {.Count = 1, .First = XBOX360_CALLBACK_OF(Walk)}; // expected-error {{XBOX360_USE_XBOX360_ENTRY}}
static STEPS OfOtherType = {.Count = 1, .First = XBOX360_ENTRY(Other)};       // expected-error-re {{{{incompatible function pointer types|cannot initialize a member subobject}}}}
static STEPS Cast = {.Count = 1, .First = (PVOID)Walk};                       // expected-error {{XBOX360_USE_XBOX360_ENTRY}}
static STEPS CastInBraces = {.Count = 1, .First = {(PVOID)Walk}};             // expected-error {{XBOX360_USE_XBOX360_ENTRY}}
static STEPS WithoutCallback = {.First = XBOX360_ENTRY(HasNoCallbackEntry)};  // console-error {{undeclared identifier '__xbox360_callback_HasNoCallbackEntry'}}

#ifdef __cplusplus
constexpr bool IsClearedForConstants() {
    STEP_ENTRY Step = XBOX360_ENTRY(Walk);

    XBOX360_CLEAR_ENTRY(Step);
    return Step.Entry == nullptr;
}
static_assert(IsClearedForConstants());
#endif

void Use(PUSBD_ASYNC_TRANSFER Transfer, PVOID Pointer) {
    XBOX360_SET_ENTRY(Empty.First, Walk);
    XBOX360_SET_ENTRY_AS(Empty.First, Walk, Named);
    XBOX360_CLEAR_ENTRY(Empty.First);
    Empty.First = Good.First;
    Empty.First.Entry(GoodTable);
    (void)GoodByName;
    (void)GoodByPlace;

    Empty.First = Walk;                                       // expected-error-re {{{{incompatible type|no viable overloaded}}}}
    Empty.First = Pointer;                                    // expected-error-re {{{{incompatible type|no viable overloaded}}}}
    Empty.First = (STEP_ENTRY){Pointer};                      // expected-error {{XBOX360_USE_XBOX360_ENTRY}}
    XBOX360_SET_ENTRY(Empty.First, HasNoCallbackEntry);       // console-error {{undeclared identifier '__xbox360_callback_HasNoCallbackEntry'}}
    XBOX360_SET_ENTRY(Empty.First, Other);                    // expected-error {{incompatible}}
    Transfer->CompletionRoutine = XBOX360_CALLBACK_OF(Other); // expected-error-re {{{{incompatible type|no viable overloaded}}}}
}
