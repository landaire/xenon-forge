/*
 * XAM system UI: sign-in, keyboard, message box, device selector, gamer
 * cards, marketplace and other system screens.
 */

#ifndef XBOX360_XAM_UI_H
#define XBOX360_XAM_UI_H

#include <xbox360/xam/xamdef.h>

XBOX360_EXTERN_C_START

/* Icon of a message box, in the low four bits of the XamShowMessageBoxUI flags. */
typedef enum _XMB_ICON {
    XMB_NOICON = 0,
    XMB_ERRORICON = 1,
    XMB_WARNINGICON = 2,
    XMB_ALERTICON = 3,
} XMB_ICON;

/* The user enters a four-key passcode, returned in MESSAGEBOX_RESULT. The box takes no buttons. */
#define XMB_PASSCODEMODE       0x00010000
/* XAM compares the entered passcode with the one the result block holds. */
#define XMB_VERIFYPASSCODEMODE 0x00020000

/* The index of the chosen button, or the four virtual key codes of a passcode. */
typedef union _MESSAGEBOX_RESULT {
    DWORD dwButtonPressed;
    WORD rgwPasscode[4];
} MESSAGEBOX_RESULT, *PMESSAGEBOX_RESULT;

C_ASSERT(sizeof(MESSAGEBOX_RESULT) == 8);

/* The kind of a tile image (XamReadImage, XamReadGameTileImage). Its values are not established;
 * the enumerator keeps the type a word wide. */
typedef enum XTILETYPE {
    XTILETYPE_FORCE_DWORD = 0x7FFFFFFF,
} XTILETYPE;

/* How the Guide opens (XamOverrideHudOpenType, the XamShowMessageBox callback). */
typedef enum XHUDOPENSTATE {
    XHUDOPENSTATE_UNKNOWN_0 = 0,
    XHUDOPENSTATE_UNKNOWN_1 = 1,
    XHUDOPENSTATE_UNKNOWN_2 = 2,
    XHUDOPENSTATE_UNKNOWN_3 = 3,
    XHUDOPENSTATE_UNKNOWN_4 = 4,
    XHUDOPENSTATE_UNKNOWN_5 = 5,
} XHUDOPENSTATE;

/* Why XamShowGoldUpgradeUI offers a Gold membership. */
typedef enum _XGOLDUPGRADE_REASON {
    XGOLDUPGRADE_REASON_UNKNOWN_5 = 5,
    XGOLDUPGRADE_REASON_UNKNOWN_6 = 6,
} XGOLDUPGRADE_REASON;

XBOX360_EXTERN_C_END

#endif
