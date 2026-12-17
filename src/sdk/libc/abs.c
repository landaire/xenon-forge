#include "libc.h"

#include <stdlib.h>

LIBC_WEAK int abs(int value)
{
    return value < 0 ? -value : value;
}

LIBC_WEAK long labs(long value)
{
    return value < 0 ? -value : value;
}

LIBC_WEAK long long llabs(long long value)
{
    return value < 0 ? -value : value;
}
