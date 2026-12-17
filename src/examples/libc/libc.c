// Uses the C library (src/sdk/libc): string functions, a struct copy that
// clang turns into a memcpy call, malloc, realloc and snprintf. The import
// listing test checks that the XEX imports only the kernel exports those
// need.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include <xbox360/xboxkrnl.h>

struct record {
    char name[48];
    unsigned int values[16];
};

static struct record saved;

int main(int argc, char **argv)
{
    struct record current;
    memset(&current, 0, sizeof(current));
    strncpy(current.name, argc > 0 ? argv[0] : "libc", sizeof(current.name) - 1);
    for (unsigned int i = 0; i < 16; i++) {
        current.values[i] = i * i;
    }
    saved = current;

    char *text = malloc(16);
    if (text == NULL) {
        return 1;
    }
    int length = snprintf(text, 16, "%s has %zu characters, %lld", saved.name, strlen(saved.name),
                          -1234567890123LL);
    char *larger = realloc(text, (size_t)length + 1);
    if (larger == NULL) {
        free(text);
        return 1;
    }
    snprintf(larger, (size_t)length + 1, "%s has %zu characters, %lld", saved.name, strlen(saved.name),
             -1234567890123LL);
    DbgPrint("libc: %s (%d)\n", larger, memcmp(&saved, &current, sizeof(saved)));
    free(larger);
    return 0;
}
