// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Bind groups: the binding model for sampled textures, samplers and uniform
//! buffers (Phase 3 shader binding, Phase 4 uniforms).
//!
//! A [`BindGroupLayout`] declares the slots a shader expects. A [`BindGroup`]
//! supplies resources for those slots. Construction checks that the resources
//! match the layout exactly: every slot is filled once, and each resource has
//! the declared type. Mismatches are rejected before any command is recorded.

use tpt_prism_image::memory::Allocation;
use tpt_prism_image::{ImageView, Sampler};

/// Maximum number of bind groups a pipeline may use.
pub const MAX_BIND_GROUPS: usize = 4;

/// Kind of resource a binding slot accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingType {
    /// A sampled image view.
    SampledTexture,
    /// A sampler.
    Sampler,
    /// A uniform buffer.
    UniformBuffer,
}

/// One slot in a bind group layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BindingEntry {
    /// Slot number as seen by the shader.
    pub binding: u32,
    /// Resource kind expected in this slot.
    pub ty: BindingType,
}

/// Errors from building layouts and bind groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindingError {
    /// The same slot number appears twice in a layout.
    DuplicateBinding {
        /// Slot number.
        binding: u32,
    },
    /// A resource was supplied for a slot the layout does not declare.
    UnknownBinding {
        /// Slot number.
        binding: u32,
    },
    /// A resource's type does not match the slot's declared type.
    TypeMismatch {
        /// Slot number.
        binding: u32,
    },
    /// A slot declared by the layout has no resource.
    MissingBinding {
        /// Slot number.
        binding: u32,
    },
}

/// The slots a shader expects in one bind group.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BindGroupLayout {
    entries: Vec<BindingEntry>,
}

impl BindGroupLayout {
    /// Creates a layout.
    ///
    /// # Errors
    /// Returns [`BindingError::DuplicateBinding`] if a slot number repeats.
    pub fn new(entries: Vec<BindingEntry>) -> Result<Self, BindingError> {
        for (i, entry) in entries.iter().enumerate() {
            if entries[..i].iter().any(|e| e.binding == entry.binding) {
                return Err(BindingError::DuplicateBinding {
                    binding: entry.binding,
                });
            }
        }
        Ok(Self { entries })
    }

    /// The declared slots.
    pub fn entries(&self) -> &[BindingEntry] {
        &self.entries
    }
}

/// A resource bound to a slot.
#[derive(Debug, Clone, Copy)]
pub enum BindingResource<'v> {
    /// A sampled image view.
    SampledTexture(ImageView<'v>),
    /// A sampler.
    Sampler(Sampler),
    /// A uniform buffer's memory.
    UniformBuffer(Allocation),
}

impl BindingResource<'_> {
    /// The kind of this resource.
    pub const fn ty(&self) -> BindingType {
        match self {
            BindingResource::SampledTexture(_) => BindingType::SampledTexture,
            BindingResource::Sampler(_) => BindingType::Sampler,
            BindingResource::UniformBuffer(_) => BindingType::UniformBuffer,
        }
    }
}

/// Resources for one layout, checked against it at construction.
#[derive(Debug)]
pub struct BindGroup<'v> {
    id: u64,
    resources: Vec<(u32, BindingResource<'v>)>,
}

impl<'v> BindGroup<'v> {
    /// Builds a bind group that fills every slot of `layout` exactly once.
    ///
    /// # Errors
    /// Returns a [`BindingError`] if a slot is missing, repeated, unknown, or
    /// given a resource of the wrong type.
    pub fn new(
        layout: &BindGroupLayout,
        resources: Vec<(u32, BindingResource<'v>)>,
    ) -> Result<Self, BindingError> {
        for (i, (slot, resource)) in resources.iter().enumerate() {
            if resources[..i].iter().any(|(s, _)| s == slot) {
                return Err(BindingError::DuplicateBinding { binding: *slot });
            }
            let entry = layout
                .entries
                .iter()
                .find(|e| e.binding == *slot)
                .ok_or(BindingError::UnknownBinding { binding: *slot })?;
            if entry.ty != resource.ty() {
                return Err(BindingError::TypeMismatch { binding: *slot });
            }
        }
        for entry in &layout.entries {
            if !resources.iter().any(|(s, _)| *s == entry.binding) {
                return Err(BindingError::MissingBinding {
                    binding: entry.binding,
                });
            }
        }
        // Content id: the same layout and resources give the same id, so a group
        // rebuilt each frame is recognised as one the device already holds.
        let id = crate::fnv1a(
            crate::FNV_OFFSET,
            format!("{layout:?}|{resources:?}").as_bytes(),
        );
        Ok(Self { id, resources })
    }

    /// Unique identifier, used when recording commands.
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// The bound resources, by slot.
    pub fn resources(&self) -> &[(u32, BindingResource<'v>)] {
        &self.resources
    }
}
