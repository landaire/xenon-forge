/*
 * Kernel cryptography (XeCrypt) and security key (XeKeys) routines.
 */

#ifndef XBOX360_XBOXKRNL_XE_H
#define XBOX360_XBOXKRNL_XE_H

#include <xbox360/xboxkrnl/ntdef.h>

XBOX360_EXTERN_C_START

/* SHA-1 state of XeCryptShaInit, XeCryptShaUpdate and XeCryptShaFinal. */
typedef struct _XECRYPT_SHA_STATE {
    ULONG Count;
    ULONG State[5];
    UCHAR Buffer[64];
} XECRYPT_SHA_STATE, *PXECRYPT_SHA_STATE;

C_ASSERT(__builtin_offsetof(XECRYPT_SHA_STATE, State) == 4);
C_ASSERT(__builtin_offsetof(XECRYPT_SHA_STATE, Buffer) == 24);
C_ASSERT(sizeof(XECRYPT_SHA_STATE) == 0x58);

/* SHA-256 state of XeCryptSha256Init, XeCryptSha256Update and XeCryptSha256Final. */
typedef struct _XECRYPT_SHA256_STATE {
    ULONG Count;
    ULONG State[8];
    UCHAR Buffer[64];
} XECRYPT_SHA256_STATE, *PXECRYPT_SHA256_STATE;

C_ASSERT(sizeof(XECRYPT_SHA256_STATE) == 0x64);

/* AES-128 key schedule of XeCryptAesKey: 11 round keys each way. */
typedef struct _XECRYPT_AES_STATE {
    ULONG EncryptKeys[11][4];
    ULONG DecryptKeys[11][4];
} XECRYPT_AES_STATE, *PXECRYPT_AES_STATE;

C_ASSERT(__builtin_offsetof(XECRYPT_AES_STATE, DecryptKeys) == 0xB0);
C_ASSERT(sizeof(XECRYPT_AES_STATE) == 0x160);

/* DES key schedule of XeCryptDesKey: 16 rounds of two words. */
typedef struct _XECRYPT_DES_STATE {
    ULONG KeyTable[32];
} XECRYPT_DES_STATE, *PXECRYPT_DES_STATE;

C_ASSERT(sizeof(XECRYPT_DES_STATE) == 0x80);

/* Triple-DES key schedules of XeCryptDes3Key. */
typedef struct _XECRYPT_DES3_STATE {
    XECRYPT_DES_STATE DesState[3];
} XECRYPT_DES3_STATE, *PXECRYPT_DES3_STATE;

C_ASSERT(sizeof(XECRYPT_DES3_STATE) == 0x180);

/* RC4 permutation and indexes of XeCryptRc4Key. */
typedef struct _XECRYPT_RC4_STATE {
    UCHAR S[256];
    UCHAR i;
    UCHAR j;
} XECRYPT_RC4_STATE, *PXECRYPT_RC4_STATE;

C_ASSERT(__builtin_offsetof(XECRYPT_RC4_STATE, i) == 0x100);
C_ASSERT(sizeof(XECRYPT_RC4_STATE) == 0x102);

/*
 * RSA key header. The modulus of Cqw quadwords follows; a private key then
 * has p, q, dp, dq and q^-1 mod p of Cqw / 2 quadwords each.
 */
typedef struct _XECRYPT_RSA {
    ULONG Cqw;
    ULONG PublicExponent;
    ULONGLONG Reserved;
} XECRYPT_RSA, *PXECRYPT_RSA;

C_ASSERT(sizeof(XECRYPT_RSA) == 0x10);

/* A 1024-bit RSA private key. */
typedef struct _XECRYPT_RSAPRV_1024 {
    XECRYPT_RSA Rsa;
    ULONGLONG Modulus[16];
    ULONGLONG P[8];
    ULONGLONG Q[8];
    ULONGLONG DP[8];
    ULONGLONG DQ[8];
    ULONGLONG CR[8];
} XECRYPT_RSAPRV_1024, *PXECRYPT_RSAPRV_1024;

C_ASSERT(sizeof(XECRYPT_RSAPRV_1024) == 0x1D0);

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
