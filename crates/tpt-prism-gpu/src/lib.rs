// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Native GPU backends for tpt-prism.
//!
//! Each backend turns the backend-agnostic layers into native objects and
//! executes recorded [`tpt_prism_command::CommandBuffer`]s. Commands refer to
//! resources by the ids the backend assigned when they were registered, so a
//! resource must be registered before a command that uses it is recorded.
//!
//! * `vulkan`: Windows and Linux (Win32 is implemented; Linux surfaces pending).
//! * `dx12`: Windows.
//! * `metal`: macOS.

#![warn(missing_docs)]

pub mod shaders;

#[cfg(windows)]
pub mod dx12;

#[cfg(any(windows, target_os = "linux"))]
pub mod vulkan;

/// Metal backend (macOS).
#[cfg(target_os = "macos")]
pub mod metal;

/// Errors from native backends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GpuError {
    /// The API loader could not be found or initialised.
    Loader(String),
    /// A native call returned a failure code.
    Native {
        /// Name of the failing call.
        call: &'static str,
        /// Raw result code from the API.
        code: i32,
    },
    /// No physical device can present to the window.
    NoSuitableAdapter,
    /// The window or the platform is not supported by this backend yet.
    Unsupported(&'static str),
    /// A resource used by a command was not registered with the device.
    NotRegistered {
        /// Kind of resource.
        kind: &'static str,
    },
    /// A resource does not fit the memory it must be bound to.
    Binding(&'static str),
}

impl std::fmt::Display for GpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GpuError::Loader(msg) => write!(f, "loader error: {msg}"),
            GpuError::Native { call, code } => write!(f, "{call} failed with code {code}"),
            GpuError::NoSuitableAdapter => write!(f, "no adapter can present to this window"),
            GpuError::Unsupported(what) => write!(f, "unsupported: {what}"),
            GpuError::NotRegistered { kind } => write!(f, "{kind} was not registered"),
            GpuError::Binding(what) => write!(f, "binding error: {what}"),
        }
    }
}

impl std::error::Error for GpuError {}
