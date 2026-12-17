// Uses only the string functions of the C library: the XEX imports nothing
// beyond the C runtime's own imports.
#include <string.h>

static char buffer[64];

int main(int argc, char **argv)
{
    if (argc < 1) {
        return 0;
    }
    memmove(buffer, argv[0], strnlen(argv[0], sizeof(buffer) - 1));
    return strcmp(buffer, "strings") == 0 ? 0 : (int)strlen(buffer);
}
