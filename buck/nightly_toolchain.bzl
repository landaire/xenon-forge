"""Generated pin for the latest tested prebuilt PPC64 toolchain."""

DEFAULT_PPC64_TOOLCHAIN = "prebuilt"

NIGHTLY_TOOLCHAIN = {
    "hosts": {
        "linux": {
            "x86_64": {
                "sha256": "3716d55db6bc0f6448470007d40b24464bd25532735b73f5ed47e13eac8d74f9",
                "strip_prefix": "xbox360-toolchain-x86_64-unknown-linux-gnu",
                "url": "https://github.com/landaire/xenon-forge/releases/download/toolchain-nightly-3d798e514151/xbox360-toolchain-x86_64-unknown-linux-gnu.tar.xz",
            },
        },
        "macos": {
            "arm64": {
                "sha256": "1effea1e2e68ac55dc108136da8b7ec0f84838c35cd79d19a18cd8e588f31ceb",
                "strip_prefix": "xbox360-toolchain-aarch64-apple-darwin",
                "url": "https://github.com/landaire/xenon-forge/releases/download/toolchain-nightly-3d798e514151/xbox360-toolchain-aarch64-apple-darwin.tar.xz",
            },
        },
        "windows": {
            "x86_64": {
                "sha256": "ce60a435c55f27eec5d4cb1f45cff4498237ec099cc497d5d52f01120e41de2a",
                "strip_prefix": "xbox360-toolchain-x86_64-pc-windows-msvc",
                "url": "https://github.com/landaire/xenon-forge/releases/download/toolchain-nightly-3d798e514151/xbox360-toolchain-x86_64-pc-windows-msvc.tar.gz",
            },
        },
    },
    "source_commit": "fe9c2f2413766849bd05080bb802e6e39b177df9",
}
