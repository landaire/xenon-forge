/*
 * XAM users and profiles: sign-in, XUIDs, profile settings, profiles on
 * storage, achievements and tiles.
 */

#ifndef XBOX360_XAM_USER_H
#define XBOX360_XAM_USER_H

#include <xbox360/xam/xamdef.h>

XBOX360_EXTERN_C_START

/* A user slot, or a choice the export makes. UserIndex arguments take these values. */
typedef enum _XUSER_INDEX {
    XUSER_INDEX_0 = 0,
    XUSER_INDEX_1 = 1,
    XUSER_INDEX_2 = 2,
    XUSER_INDEX_3 = 3,
    /* No user, for operations on behalf of the title itself. */
    XUSER_INDEX_NONE = 0xFE,
    /* Any signed-in user or connected controller, as the export decides. */
    XUSER_INDEX_ANY = 0xFF,
} XUSER_INDEX;

/* Sign-in state of a user slot. */
typedef enum _XUSER_SIGNIN_STATE {
    eXUserSigninState_NotSignedIn = 0,
    eXUserSigninState_SignedInLocally = 1,
    eXUserSigninState_SignedInToLive = 2,
} XUSER_SIGNIN_STATE;

/* Data type of a NUL-terminated UTF-16 string in XUSER_DATA. */
#define XUSER_DATA_TYPE_UNICODE 4

/*
 * A typed setting value. The type byte is at +0 and the value at +8; a
 * string is its byte length at +8 and its address at +0xC.
 */
typedef struct _XUSER_DATA {
    BYTE type;
    BYTE Reserved[7];
    union {
        LONG nData;
        struct {
            DWORD cbData;
            PWSTR pwszData;
        } string;
        DWORD Value[2];
    };
} XUSER_DATA, *PXUSER_DATA;

C_ASSERT(sizeof(XUSER_DATA) == 0x10);
C_ASSERT(__builtin_offsetof(XUSER_DATA, string) == 8);

/*
 * One profile of XamProfileEnumerate. The first 8 bytes are the offline
 * XUID; the account data after it is not decoded here.
 */
typedef struct _XPROFILE_ENUM_RESULT {
    XUID xuidOffline;
    BYTE Account[0x180];
} XPROFILE_ENUM_RESULT, *PXPROFILE_ENUM_RESULT;

C_ASSERT(sizeof(XPROFILE_ENUM_RESULT) == 0x188);

XBOX360_EXTERN_C_END

#endif
