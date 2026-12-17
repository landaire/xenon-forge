/*
 * Video display driver: display modes, the GPU command processor and front
 * buffer swaps.
 */

#ifndef XBOX360_XBOXKRNL_VD_H
#define XBOX360_XBOXKRNL_VD_H

#include <xbox360/xboxkrnl/ntdef.h>

XBOX360_EXTERN_C_START

/* Display information block that VdGetCurrentDisplayInformation fills. */
typedef struct _VD_DISPLAY_INFORMATION {
    USHORT SurfaceWidth;
    USHORT SurfaceHeight;
    UCHAR ColorSpace;
    UCHAR Reserved005[3];
    ULONG Left;
    ULONG Top;
    ULONG Right;
    ULONG Bottom;
    ULONG ScaledWidth;
    ULONG ScaledHeight;
    ULONG Reserved020[14];
} VD_DISPLAY_INFORMATION, *PVD_DISPLAY_INFORMATION;

C_ASSERT(__builtin_offsetof(VD_DISPLAY_INFORMATION, ColorSpace) == 4);
C_ASSERT(__builtin_offsetof(VD_DISPLAY_INFORMATION, Left) == 8);
C_ASSERT(__builtin_offsetof(VD_DISPLAY_INFORMATION, ScaledHeight) == 0x1C);
C_ASSERT(sizeof(VD_DISPLAY_INFORMATION) == 0x58);

/*
 * System command buffer descriptor that VdGetSystemCommandBuffer fills and
 * VdSwap reads.
 */
typedef struct _VD_SYSTEM_COMMAND_BUFFER {
    /* GPU address of the buffer, or 0 when the kernel has none. */
    ULONG Address;
    ULONG Dwords;
    /* Nonzero when the following state is valid for the swap outputs. */
    ULONG State;
    ULONG Reserved00C[34];
} VD_SYSTEM_COMMAND_BUFFER, *PVD_SYSTEM_COMMAND_BUFFER;

C_ASSERT(sizeof(VD_SYSTEM_COMMAND_BUFFER) == 0x94);

/* Parameter block of VdSetDisplayModeOverride. */
typedef struct _VD_DISPLAY_MODE_OVERRIDE_PARAMETERS {
    /* sizeof(VD_DISPLAY_MODE_OVERRIDE_PARAMETERS). */
    ULONG Size;
    ULONG Reserved004[2];
    /* Retry index of the override. */
    UCHAR Attempt;
    UCHAR Reserved00D[3];
} VD_DISPLAY_MODE_OVERRIDE_PARAMETERS, *PVD_DISPLAY_MODE_OVERRIDE_PARAMETERS;

C_ASSERT(__builtin_offsetof(VD_DISPLAY_MODE_OVERRIDE_PARAMETERS, Attempt) == 0xC);
C_ASSERT(sizeof(VD_DISPLAY_MODE_OVERRIDE_PARAMETERS) == 0x10);

/*
 * Block that VdGetDisplayDiscoveryData fills. Only bytes +0, +4 and the
 * unaligned ULONG at +0x1D are known to be used.
 */
typedef struct _VD_DISPLAY_DISCOVERY_DATA {
    ULONG Reserved000[20];
} VD_DISPLAY_DISCOVERY_DATA, *PVD_DISPLAY_DISCOVERY_DATA;

C_ASSERT(sizeof(VD_DISPLAY_DISCOVERY_DATA) == 0x50);

/*
 * Mode reported by VdEnumerateVideoModes. Source and Preference rank the
 * EDID entry the mode came from; DisplayType is the display type value.
 */
#pragma pack(push, 2)
typedef struct _VD_VIDEO_MODE_INFO {
    USHORT Size;
    USHORT Width;
    USHORT Height;
    UCHAR Source;
    UCHAR Preference;
    FLOAT RefreshRate;
    ULONG ModeID : 8;
    ULONG Reserved : 19;
    ULONG Audio : 1;
    ULONG YCbCr : 1;
    ULONG Interlaced : 1;
    ULONG StandardAspectRatio : 1;
    ULONG Valid : 1;
    ULONG PixelRate;
    UCHAR DisplayType;
    UCHAR PixelRepetition;
} VD_VIDEO_MODE_INFO, *PVD_VIDEO_MODE_INFO;
#pragma pack(pop)

C_ASSERT(__builtin_offsetof(VD_VIDEO_MODE_INFO, RefreshRate) == 8);
C_ASSERT(sizeof(VD_VIDEO_MODE_INFO) == 0x16);

/* Called for each mode by VdEnumerateVideoModes; returns zero to stop. */
typedef ULONG (*PVD_ENUMERATE_VIDEO_MODES_ROUTINE)(const VD_VIDEO_MODE_INFO *Mode, PVOID Context);

/* Called by VdShutdownEngines with the context given to VdInitializeEngines. */
typedef VOID (*PVD_ENGINES_SHUTDOWN_ROUTINE)(PVOID Context);

/* Called by the graphics interrupt handler with (0, Context). */
typedef VOID (*PVD_GRAPHICS_INTERRUPT_ROUTINE)(ULONG Source, PVOID Context);

XBOX360_EXTERN_C_END

#endif
