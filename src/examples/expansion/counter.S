// ExExpansionCall(0x434E5452, Amount, &Total, 0, 0) adds Amount to a counter
// and stores the total.
//
// The kernel calls the first instruction in the caller's context, with r3 =
// the address of the data of the section and r4-r7 = the four arguments. r3 is
// the status that the caller gets.
        .text
        lwz     8, 0(3)
        add     8, 8, 4
        stw     8, 0(3)
        stw     8, 0(5)
        li      3, 0                    // STATUS_SUCCESS
        blr
