#include <xtl.h>
#include <stdio.h>

// The names, the counters and the cursor are addresses in the module, which
// change when it moves.
static const char *const Names[] = {"first", "second", "third"};
static int Counters[0x9000];
static int *volatile Cursor = &Counters[0x8FF0];

extern "C" const char *ModuleName(DWORD Index)
{
    if (Index >= ARRAYSIZE(Names))
    {
        return "none";
    }

    Counters[Index * 0x1000]++;
    (*Cursor)++;
    return Names[Index];
}

#pragma comment(linker, "/EXPORT:ModuleName,@1")

BOOL WINAPI DllMain(HANDLE Module, DWORD Reason, LPVOID)
{
    if (Reason == DLL_PROCESS_ATTACH)
    {
        char Line[64];
        _snprintf_s(Line, sizeof(Line), _TRUNCATE, "module at %p\n", Module);
        OutputDebugStringA(Line);
    }
    return TRUE;
}
