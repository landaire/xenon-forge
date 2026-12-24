// ExExpansionCall(EXPANSION_ID, &Version, 0, 0, 0) stores the first eight bytes
// of the hypervisor.
        .text
        stwu    1, -0x60(1)
        stw     4, 0x50(1)

        // HvxExpansionCall(EXPANSION_ID). The number of the system call is
        // that of build 17489.
        lis     3, EXPANSION_ID@h
        ori     3, 3, EXPANSION_ID@l
        li      0, 0x71
        sc

        // The system call keeps r1 and LR and clears r4-r12.
        lwz     4, 0x50(1)
        std     3, 0(4)
        li      3, 0                    // STATUS_SUCCESS
        addi    1, 1, 0x60
        blr
