"""Configuration transitions into the Xbox 360 target, and execution platforms."""

load("@prelude//cfg/exec_platform:marker.bzl", "get_exec_platform_marker")

def _host_execution_platform_impl(ctx: AnalysisContext) -> list[Provider]:
    constraints = dict()
    constraints.update(ctx.attrs.cpu_configuration[ConfigurationInfo].constraints)
    constraints.update(ctx.attrs.os_configuration[ConfigurationInfo].constraints)
    for value in ctx.attrs.constraint_values:
        info = value[ConstraintValueInfo]
        constraints[info.setting.label] = info
    return [
        DefaultInfo(),
        ExecutionPlatformInfo(
            label = ctx.label.raw_target(),
            configuration = ConfigurationInfo(
                constraints = constraints,
                values = {},
            ),
            executor_config = CommandExecutorConfig(
                local_enabled = True,
                # Also with a cache: remote execution would prepare every
                # action for the remote side, which takes the daemon far more
                # memory.
                remote_enabled = False,
                remote_cache_enabled = ctx.attrs.action_cache,
                allow_cache_uploads = ctx.attrs.action_cache,
                use_windows_path_separators = ctx.attrs.use_windows_path_separators,
            ),
        ),
    ]

# The detected host execution platform with `constraint_values` added. With
# `action_cache`, it shares results through the action cache of
# `[buck2_re_client]`.
host_execution_platform = rule(
    impl = _host_execution_platform_impl,
    attrs = {
        "action_cache": attrs.bool(default = False),
        "constraint_values": attrs.list(attrs.dep(providers = [ConstraintValueInfo])),
        "cpu_configuration": attrs.dep(providers = [ConfigurationInfo]),
        "os_configuration": attrs.dep(providers = [ConfigurationInfo]),
        "use_windows_path_separators": attrs.bool(),
    },
)

def _execution_platforms_impl(ctx: AnalysisContext) -> list[Provider]:
    platforms = []
    for dep in ctx.attrs.platforms:
        registration = dep.get(ExecutionPlatformRegistrationInfo)
        if registration:
            platforms.extend(registration.platforms)
        else:
            platforms.append(dep[ExecutionPlatformInfo])
    return [
        DefaultInfo(),
        ExecutionPlatformRegistrationInfo(
            platforms = platforms,
            exec_marker_constraint = get_exec_platform_marker(),
        ),
    ]

# The execution platforms of `platforms` (platforms or registrations), in
# order; Buck2 uses the first compatible one.
execution_platforms = rule(
    impl = _execution_platforms_impl,
    attrs = {
        "platforms": attrs.list(attrs.dep()),
    },
)

_REFS = {
    "cpu": "prelude//cpu/constraints:cpu",
    "os": "prelude//os/constraints:os",
    "sysroot_core": "xbox360//platforms:sysroot-core",
    "sysroot_std": "xbox360//platforms:sysroot-std",
    "sysroot_std_system": "xbox360//platforms:sysroot-std-system",
    "xbox": "xbox360//platforms:target[xbox]",
}

def _with_constraints(platform: PlatformInfo, label: str, remove: list, add: list) -> PlatformInfo:
    constraints = {
        setting: value
        for setting, value in platform.configuration.constraints.items()
        if setting not in [r[ConstraintSettingInfo].label for r in remove]
    }
    for value in add:
        info = value[ConstraintValueInfo]
        constraints[info.setting.label] = info
    return PlatformInfo(
        label = label,
        configuration = ConfigurationInfo(
            constraints = constraints,
            values = platform.configuration.values,
        ),
    )

# The standard library of a crate for the console: core, alloc and
# compiler_builtins, also std, or the std of system modules, whose threads
# start in the system process and whose sockets open as the system.
XBOX360_SYSROOTS = ["core", "std", "std-system"]

def _console(platform: PlatformInfo, refs: struct, sysroot: str) -> PlatformInfo:
    # The host os and cpu are removed so that selects written for host
    # platforms (for example in generated third-party rules) fall back to
    # their defaults.
    return _with_constraints(
        platform,
        "xbox360-" + sysroot,
        remove = [refs.os, refs.cpu],
        add = [refs.xbox, getattr(refs, "sysroot_" + sysroot.replace("-", "_"))],
    )

def _core_impl(platform: PlatformInfo, refs: struct) -> PlatformInfo:
    return _console(platform, refs, "core")

def _sysroot_impl(platform: PlatformInfo, refs: struct, attrs: struct) -> PlatformInfo:
    return _console(platform, refs, attrs.sysroot)

# The console, for rules without Rust code.
xbox360_core_transition = transition(impl = _core_impl, refs = _REFS)

# The console with the standard library that the attribute `sysroot` of the
# rule names, one of XBOX360_SYSROOTS.
xbox360_sysroot_transition = transition(impl = _sysroot_impl, refs = _REFS, attrs = ["sysroot"])

def _sysroot_build_transition_impl(ctx: AnalysisContext) -> list[Provider]:
    none = ctx.attrs.sysroot_none[ConstraintValueInfo]

    def impl(platform: PlatformInfo) -> PlatformInfo:
        constraints = dict(platform.configuration.constraints)
        constraints[none.setting.label] = none
        return PlatformInfo(
            label = "xbox360-sysroot",
            configuration = ConfigurationInfo(
                constraints = constraints,
                values = platform.configuration.values,
            ),
        )

    return [DefaultInfo(), TransitionInfo(impl = impl)]

# Configures the standard library crates, which the toolchain compiles
# without a sysroot. Toolchain rules cannot transition their own deps, so
# the toolchain reaches the crates through `transition_alias` targets that
# use this as their incoming transition.
sysroot_build_transition = rule(
    impl = _sysroot_build_transition_impl,
    attrs = {
        "sysroot_none": attrs.dep(providers = [ConstraintValueInfo]),
    },
    is_configuration_rule = True,
)

def _host_tool_build_transition_impl(ctx: AnalysisContext) -> list[Provider]:
    ppc32 = ctx.attrs.ppc32[ConstraintValueInfo]

    def impl(platform: PlatformInfo) -> PlatformInfo:
        constraints = dict(platform.configuration.constraints)
        constraints[ppc32.setting.label] = ppc32
        return PlatformInfo(
            label = "host-tool",
            configuration = ConfigurationInfo(
                constraints = constraints,
                values = platform.configuration.values,
            ),
        )

    return [DefaultInfo(), TransitionInfo(impl = impl)]

# Standalone host tools exchange files with the target compiler and do not
# consume its Rust metadata. Build them with the release compiler even when
# the title selects the source-built PPC64 compiler.
host_tool_build_transition = rule(
    impl = _host_tool_build_transition_impl,
    attrs = {
        "ppc32": attrs.dep(providers = [ConstraintValueInfo]),
    },
    is_configuration_rule = True,
)
