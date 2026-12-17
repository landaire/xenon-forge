// Calls imports that the SDK declares from its API descriptions
// (src/sdk/api): a kernel function and data export and a XAM function, with
// no thunk of its own. The import listing test checks the records of the XEX.
#include <xbox360/xbox360.h>

static unsigned int Page[1024] __attribute__((aligned(4096)));

int main(int argc, char **argv) {
    (void)argc;
    (void)argv;
    // 0x04: PAGE_READWRITE.
    MmSetAddressProtect(Page, sizeof(Page), 0x04);
    NetDll_WSASetLastError(0);
    DbgPrint("imports: event object type at %p\n", (void *)&ExEventObjectType);
    return 0;
}
