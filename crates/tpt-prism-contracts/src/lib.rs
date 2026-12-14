// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Formal specification layer for tpt-prism.
//!
//! This crate holds the type-state markers used across the workspace and the
//! `requires!` / `ensures!` contract macros. Contracts are `debug_assert!`
//! backed: they are checked in debug builds and compile to nothing in release.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod sealed {
    /// Prevents downstream crates from defining new state markers.
    pub trait Sealed {}
}

/// Marker trait for type-state parameters. It is sealed, so only this crate
/// defines the set of states.
pub trait State: sealed::Sealed + 'static {}

macro_rules! define_states {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Clone, Copy, PartialEq, Eq)]
            pub struct $name;
            impl sealed::Sealed for $name {}
            impl State for $name {}
        )*
    };
}

define_states! {
    /// Command encoder is recording outside any pass.
    Idle,
    /// Command encoder is inside a render pass.
    InRenderPass,
    /// Command encoder is inside a compute pass (stub for v1.0).
    InComputePass,
    /// A swapchain image has been acquired and may be rendered to.
    Acquired,
    /// A swapchain image has been rendered and may be presented.
    Rendered,
    /// A swapchain image has been handed to the presentation engine.
    Presented,
}

/// Precondition contract. Checked in debug builds only.
///
/// ```
/// use tpt_prism_contracts::requires;
/// let offset = 8u64;
/// requires!(offset % 4 == 0, "offset must be 4-byte aligned");
/// ```
#[macro_export]
macro_rules! requires {
    ($cond:expr $(, $($arg:tt)+)?) => {
        debug_assert!($cond $(, $($arg)+)?)
    };
}

/// Postcondition contract. Checked in debug builds only.
///
/// ```
/// use tpt_prism_contracts::ensures;
/// let len = 3usize;
/// ensures!(len > 0, "result must be non-empty");
/// ```
#[macro_export]
macro_rules! ensures {
    ($cond:expr $(, $($arg:tt)+)?) => {
        debug_assert!($cond $(, $($arg)+)?)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_are_zero_sized() {
        assert_eq!(std::mem::size_of::<Idle>(), 0);
        assert_eq!(std::mem::size_of::<InRenderPass>(), 0);
        assert_eq!(std::mem::size_of::<Acquired>(), 0);
    }
}
