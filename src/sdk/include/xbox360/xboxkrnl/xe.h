/*
 * Kernel cryptography (XeCrypt) and security key (XeKeys) routines.
 */

#ifndef XBOX360_XBOXKRNL_XE_H
#define XBOX360_XBOXKRNL_XE_H

#include <xbox360/xboxkrnl/ntdef.h>

XBOX360_EXTERN_C_START

/* DES key schedule of XeCryptDesKey: 16 rounds of two words. */
typedef struct _XECRYPT_DES_STATE {
    ULONG KeyTable[32];
} XECRYPT_DES_STATE, *PXECRYPT_DES_STATE;

C_ASSERT(sizeof(XECRYPT_DES_STATE) == 0x80);

/* Direction of an AES-GCM operation (XeCryptAesGcmInitialize). */
typedef enum _XECRYPT_AESGCM_DIRECTION {
    XeCryptAesGcmEncrypt = 0,
    XeCryptAesGcmDecrypt = 1,
} XECRYPT_AESGCM_DIRECTION;

/* What XeCryptAesGcmUpdate takes in: the IV, additional data, the text, or the end. */
typedef enum _XECRYPT_AESGCM_STAGE {
    XeCryptAesGcmStageNone = 0,
    XeCryptAesGcmStageInitialized = 1,
    XeCryptAesGcmStageIv = 2,
    XeCryptAesGcmStageAad = 3,
    XeCryptAesGcmStageText = 4,
    XeCryptAesGcmStageFinal = 5,
} XECRYPT_AESGCM_STAGE;

/* Key id of XeKeysGetKey: the 12-digit console serial number. */
#define XEKEYS_KEY_CONSOLE_SERIAL_NUMBER 0x14

/* Console identifier: 5 bytes. */
#define XE_CONSOLE_ID_SIZE 5

typedef struct _XE_CONSOLE_ID {
    UCHAR Bytes[XE_CONSOLE_ID_SIZE];
} XE_CONSOLE_ID, *PXE_CONSOLE_ID;

C_ASSERT(sizeof(XE_CONSOLE_ID) == 5);

/*
 * XeKeysGetConsoleType value bit: the console certificate is signed with
 * public key 0x3A; without it, with key 0x3C.
 */
#define XE_CONSOLE_TYPE_KEY_3A 0x80000000

XBOX360_EXTERN_C_END

#endif
