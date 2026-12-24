// Runs in the hypervisor, in 64-bit mode with real addresses. r2 is the address
// of the hypervisor image, which starts with its magic and its build.
        .text
        ld      3, 0(2)
        blr
