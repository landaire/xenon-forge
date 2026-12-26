//! Entries for the kernel, which calls with the console's convention. They
//! run behind the entry bridge of `xbox360-sys`. In programs for other
//! systems, which only tests are, an entry is the function itself.

/// The address of an entry of the type `$type` that runs `$target`, a function
/// of that type.
#[cfg(any(target_os = "xbox360", xbox360_docs))]
#[doc(hidden)]
#[macro_export]
macro_rules! __entry {
    ($type:ty, $target:ident) => {{
        const _: $type = $target;

        $crate::sys::bridged!(entry, $target);

        // SAFETY: the bridge passes the arguments and the result of the
        // target on, which has this type.
        unsafe { ::core::mem::transmute::<unsafe extern "C" fn(), $type>(entry) }
    }};
}

#[cfg(not(any(target_os = "xbox360", xbox360_docs)))]
#[doc(hidden)]
#[macro_export]
macro_rules! __entry {
    ($type:ty, $target:ident) => {{
        let entry: $type = $target;

        entry
    }};
}

/// The entry point of the module, which runs `$target`.
#[cfg(any(target_os = "xbox360", xbox360_docs))]
#[doc(hidden)]
#[macro_export]
macro_rules! __start {
    ($target:ident) => {
        $crate::sys::bridged!(#[unsafe(no_mangle)] pub _start, $target);
    };
}

#[cfg(not(any(target_os = "xbox360", xbox360_docs)))]
#[doc(hidden)]
#[macro_export]
macro_rules! __start {
    ($target:ident) => {};
}
