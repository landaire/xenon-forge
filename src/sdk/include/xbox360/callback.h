/*
 * Functions that the console calls through a pointer, such as the routines of
 * a driver.
 */

#ifndef XBOX360_CALLBACK_H
#define XBOX360_CALLBACK_H

/*
 * The console calls with its own calling convention, which expects r14-r31
 * back in full 64 bits. Code of the powerpc (SysV) code generation saves only
 * their low words, so a function whose address the console gets needs an entry
 * that saves them. XBOX360_CALLBACK(function), at file scope after a
 * declaration of `function`, defines that entry. XBOX360_CALLBACK_OF(function)
 * is its address, with the type of `function`, so a wrong signature does not
 * compile. `function` takes at most eight 32-bit integer or pointer arguments
 * and returns a 32-bit result or none.
 *
 * XBOX360_CALLBACK_AS(function, name) is for a function without a plain name,
 * such as a static member function of a class; XBOX360_CALLBACK_AS_OF(function,
 * name) is its address. `name` is an identifier that the file uses once.
 *
 * The code generation of powerpc64 (_XBOX_VER) follows the console's
 * convention; there the address is that of the function itself, as it is in
 * tests that run on the host.
 */
#if defined(_XBOX_VER) || !defined(__powerpc__)
#ifdef __cplusplus
#define XBOX360_CALLBACK(function) static_assert(sizeof(&(function)) != 0, "")
#else
#define XBOX360_CALLBACK(function) _Static_assert(sizeof(&(function)) != 0, "")
#endif
#define XBOX360_CALLBACK_OF(function)          (&(function))
#define XBOX360_CALLBACK_AS(function, name)    XBOX360_CALLBACK(function)
#define XBOX360_CALLBACK_AS_OF(function, name) XBOX360_CALLBACK_OF(function)
#else
#define XBOX360_CALLBACK(function)             XBOX360_CALLBACK_AS(function, function)
#define XBOX360_CALLBACK_OF(function)          XBOX360_CALLBACK_AS_OF(function, function)
#define XBOX360_CALLBACK_AS(function, name)    XBOX360_CALLBACK_IMPL(function, __xbox360_callback_##name)
#define XBOX360_CALLBACK_AS_OF(function, name) (&__xbox360_callback_##name)

/* XBOX360_CALLBACK with `name`, the symbol of the entry, which is local to the file. */
#define XBOX360_CALLBACK_IMPL(function, name)                              \
    __attribute__((used)) static __typeof__(function) *const name##_target \
        __asm__(#name "_target") = function;                               \
    extern __typeof__(function) name __asm__(#name);                       \
    __asm__(".pushsection .text." #name ", \"ax\", @progbits\n"            \
            ".type " #name ", @function\n"                                 \
            ".balign 4\n" #name ":\n"                                      \
            "lis 12, " #name "_target@ha\n"                                \
            "lwz 12, " #name "_target@l(12)\n"                             \
            "b __xbox360_callback_bridge\n"                                \
            ".size " #name ", . - " #name "\n"                             \
            ".popsection")

/*
 * Calls the function in r12 with r3-r10 unchanged and r14-r31 saved. A module
 * has one, whatever the number of its sources and entries.
 */
__asm__(".pushsection .text.__xbox360_callback_bridge, \"axG\", @progbits, "
        "__xbox360_callback_bridge, comdat\n"
        ".weak __xbox360_callback_bridge\n"
        ".type __xbox360_callback_bridge, @function\n"
        ".balign 4\n"
        "__xbox360_callback_bridge:\n"
        "stwu 1, -0xe0(1)\n"
        "mflr 0\n"
        "stw 0, 0x8(1)\n"
        ".irp reg, 14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31\n"
        "std \\reg, 0x50 + 8 * (\\reg - 14)(1)\n"
        ".endr\n"
        "mtctr 12\n"
        "bctrl\n"
        ".irp reg, 14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31\n"
        "ld \\reg, 0x50 + 8 * (\\reg - 14)(1)\n"
        ".endr\n"
        "lwz 0, 0x8(1)\n"
        "mtlr 0\n"
        "addi 1, 1, 0xe0\n"
        "blr\n"
        ".size __xbox360_callback_bridge, . - __xbox360_callback_bridge\n"
        ".popsection");
#endif

/*
 * A field of a record that holds a routine for the console to call. It takes no
 * plain function, no PVOID and no NULL, so a forgotten entry does not compile:
 *
 *     XBOX360_ENTRY_TYPE(STEP_ENTRY, VOID, PVOID Context);
 *     typedef struct _STEPS { STEP_ENTRY First; } STEPS;
 *
 *     XBOX360_CALLBACK(Walk);
 *     static STEPS Steps = {.First = XBOX360_ENTRY(Walk)};
 *     XBOX360_SET_ENTRY(Steps.First, Walk);
 *
 * XBOX360_ENTRY is for initializers, XBOX360_SET_ENTRY for assignments. The forms
 * with _AS are for a function that has its entry from XBOX360_CALLBACK_AS.
 * XBOX360_CLEAR_ENTRY empties the field, and a field that an initializer leaves
 * out is empty. The field has the layout of a pointer. Who calls the routine
 * finds it in the member Entry; a module never writes that itself, because
 * nothing is checked there.
 *
 * An initializer without a name reaches the first member. C converts a PVOID to
 * every pointer but to no enumeration, and C++ to no pointer.
 */
#ifdef __cplusplus
struct XBOX360_USE_XBOX360_ENTRY;
#define XBOX360_ENTRY_UNSET struct XBOX360_USE_XBOX360_ENTRY *
#else
enum XBOX360_USE_XBOX360_ENTRY { XBOX360_NO_ENTRY };
#define XBOX360_ENTRY_UNSET enum XBOX360_USE_XBOX360_ENTRY
#endif

#define XBOX360_ENTRY_TYPE(name, result, ...) \
    typedef union name {                      \
        XBOX360_ENTRY_UNSET Unset;            \
        result (*Entry)(__VA_ARGS__);         \
    } name

#define XBOX360_ENTRY(function)          {.Entry = XBOX360_CALLBACK_OF(function)}
#define XBOX360_ENTRY_AS(function, name) {.Entry = XBOX360_CALLBACK_AS_OF(function, name)}

#define XBOX360_SET_ENTRY(field, function) ((void)((field).Entry = XBOX360_CALLBACK_OF(function)))
#define XBOX360_SET_ENTRY_AS(field, function, name) \
    ((void)((field).Entry = XBOX360_CALLBACK_AS_OF(function, name)))
#define XBOX360_CLEAR_ENTRY(field) ((void)((field).Entry = 0))

#endif
