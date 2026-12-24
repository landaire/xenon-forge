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
    "target": "xbox360//platforms:target",
    "cpu": "prelude//cpu/constraints:cpu",
    "os": "prelude//os/constraints:os",
    "sysroot": "xbox360//platforms:sysroot",
    "sysroot_core": "xbox360//platforms:sysroot-core",
    "sysroot_none": "xbox360//platforms:sysroot-none",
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

def _title(platform: PlatformInfo, refs: struct, sysroot, label: str) -> PlatformInfo:
    # The host os and cpu are removed so that selects written for host
    # platforms (for example in generated third-party rules) fall back to
    # their defaults.
    return _with_constraints(
        platform,
        label,
        remove = [refs.os, refs.cpu],
        add = [refs.xbox, sysroot],
    )

def _core_impl(platform: PlatformInfo, refs: struct) -> PlatformInfo:
    return _title(platform, refs, refs.sysroot_core, "xbox360-core")

def _std_impl(platform: PlatformInfo, refs: struct) -> PlatformInfo:
    return _title(platform, refs, refs.sysroot_std, "xbox360-std")

def _std_system_impl(platform: PlatformInfo, refs: struct) -> PlatformInfo:
    return _title(platform, refs, refs.sysroot_std_system, "xbox360-std-system")

xbox360_core_transition = transition(impl = _core_impl, refs = _REFS)

xbox360_std_transition = transition(impl = _std_impl, refs = _REFS)

xbox360_std_system_transition = transition(impl = _std_system_impl, refs = _REFS)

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
