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
 * The code generation of powerpc64 (_XBOX_VER) follows the console's
 * convention; there the address is that of the function itself.
 */
#ifdef _XBOX_VER
#define XBOX360_CALLBACK(function)    _Static_assert(sizeof(&(function)) != 0, "")
#define XBOX360_CALLBACK_OF(function) (&(function))
#else
#define XBOX360_CALLBACK(function)    XBOX360_CALLBACK_IMPL(function, __xbox360_callback_##function)
#define XBOX360_CALLBACK_OF(function) (&__xbox360_callback_##function)

/* XBOX360_CALLBACK with `name`, the symbol of the entry, which is local to the file. */
#define XBOX360_CALLBACK_IMPL(function, name)                                       \
    __attribute__((used)) static __typeof__(function) *const name##_target          \
        __asm__(#name "_target") = function;                                        \
    extern __typeof__(function) name __asm__(#name);                                \
    __asm__(".pushsection .text." #name ", \"ax\", @progbits\n"                     \
            ".type " #name ", @function\n"                                          \
            ".balign 4\n" #name ":\n"                                               \
            "stwu 1, -0xe0(1)\n"                                                    \
            "mflr 0\n"                                                              \
            "stw 0, 0x8(1)\n"                                                       \
            ".irp reg, 14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31\n"     \
            "std \\reg, 0x50 + 8 * (\\reg - 14)(1)\n"                               \
            ".endr\n"                                                               \
            "lis 12, " #name "_target@ha\n"                                         \
            "lwz 12, " #name "_target@l(12)\n"                                      \
            "mtctr 12\n"                                                            \
            "bctrl\n"                                                               \
            ".irp reg, 14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31\n"     \
            "ld \\reg, 0x50 + 8 * (\\reg - 14)(1)\n"                                \
            ".endr\n"                                                               \
            "lwz 0, 0x8(1)\n"                                                       \
            "mtlr 0\n"                                                              \
            "addi 1, 1, 0xe0\n"                                                     \
            "blr\n"                                                                 \
            ".size " #name ", . - " #name "\n"                                      \
            ".popsection")
#endif

#endif
