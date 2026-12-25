// ExExpansionCall(0x434F4E53, Index, &Value, 0, 0) stores one of two constants.
#ifdef CONSTANTS_FIRST
        .section .rodata, "a"
Constants:
        .long   0x11111111, 0x22222222
#endif

        .text
        // The console relocates nothing, so the address of the constants comes
        // from that of the code.
        mflr    8
        bcl     20, 31, 1f
1:      mflr    9
        mtlr    8
        addis   9, 9, (Constants - 1b)@ha
        addi    9, 9, (Constants - 1b)@l
        rlwinm  4, 4, 2, 29, 29         // Index & 1, in bytes
        lwzx    9, 9, 4
        stw     9, 0(5)
        li      3, 0                    // STATUS_SUCCESS
        blr

#ifndef CONSTANTS_FIRST
        .section .rodata, "a"
Constants:
        .long   0x11111111, 0x22222222
#endif
