// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Uniform buffers and the `Mat4` type used for MVP matrices (Phase 4).
//!
//! Matrices are column-major, as GPU shaders expect. Perspective projection
//! maps depth to `[0, 1]`, which is the convention of Vulkan, Metal and DX12.

use crate::memory::{upload, GpuMemory, MemoryError, StorageBuffer};
use tpt_prism_contracts::requires;

/// Minimum offset alignment for uniform data on the target APIs.
pub const UNIFORM_ALIGNMENT: u64 = 256;

/// A 4x4 column-major matrix of `f32`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mat4 {
    /// Columns: `cols[c][r]` is row `r` of column `c`.
    pub cols: [[f32; 4]; 4],
}

impl Mat4 {
    /// The identity matrix.
    pub const IDENTITY: Mat4 = Mat4 {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    /// Translation by `(x, y, z)`.
    pub const fn translation(x: f32, y: f32, z: f32) -> Mat4 {
        Mat4 {
            cols: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
                [x, y, z, 1.0],
            ],
        }
    }

    /// Rotation about the X axis by `radians`, right-handed.
    pub fn rotation_x(radians: f32) -> Mat4 {
        let (s, c) = radians.sin_cos();
        Mat4 {
            cols: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, c, s, 0.0],
                [0.0, -s, c, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    /// Rotation about the Y axis by `radians`, right-handed.
    pub fn rotation_y(radians: f32) -> Mat4 {
        let (s, c) = radians.sin_cos();
        Mat4 {
            cols: [
                [c, 0.0, -s, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [s, 0.0, c, 0.0],
                [0.0, 0.0, 0.0, 1.0],
            ],
        }
    }

    /// Right-handed perspective projection with depth in `[0, 1]`.
    ///
    /// # Contracts
    /// - requires: `fov_y` is in `(0, π)`
    /// - requires: `aspect > 0`
    /// - requires: `0 < near < far`
    pub fn perspective_rh_zo(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
        requires!(
            fov_y > 0.0 && fov_y < std::f32::consts::PI,
            "fov_y must be in (0, pi)"
        );
        requires!(aspect > 0.0, "aspect must be positive");
        requires!(near > 0.0 && near < far, "require 0 < near < far");
        let f = 1.0 / (fov_y * 0.5).tan();
        Mat4 {
            cols: [
                [f / aspect, 0.0, 0.0, 0.0],
                [0.0, f, 0.0, 0.0],
                [0.0, 0.0, far / (near - far), -1.0],
                [0.0, 0.0, (far * near) / (near - far), 0.0],
            ],
        }
    }

    /// Matrix product `self * rhs`.
    pub fn multiply(self, rhs: Mat4) -> Mat4 {
        let mut cols = [[0.0f32; 4]; 4];
        for (c, out_col) in cols.iter_mut().enumerate() {
            for (r, out) in out_col.iter_mut().enumerate() {
                *out = (0..4).map(|k| self.cols[k][r] * rhs.cols[c][k]).sum();
            }
        }
        Mat4 { cols }
    }

    /// Applies the matrix to a point, returning `(x, y, z, w)`.
    pub fn transform(&self, p: [f32; 4]) -> [f32; 4] {
        let mut out = [0.0f32; 4];
        for (r, o) in out.iter_mut().enumerate() {
            *o = (0..4).map(|c| self.cols[c][r] * p[c]).sum();
        }
        out
    }

    /// The 64 bytes of the matrix in column-major order, in native endianness.
    pub fn to_bytes(&self) -> [u8; 64] {
        let mut bytes = [0u8; 64];
        let floats = self.cols.iter().flatten();
        for (chunk, value) in bytes.chunks_exact_mut(4).zip(floats) {
            chunk.copy_from_slice(&value.to_ne_bytes());
        }
        bytes
    }
}

/// A uniform buffer in GPU-visible memory.
#[derive(Debug, PartialEq, Eq)]
pub struct UniformBuffer {
    buffer: StorageBuffer,
}

impl UniformBuffer {
    /// Reserves `size` bytes, rounded up to a multiple of [`UNIFORM_ALIGNMENT`] so the
    /// whole range can be bound as a constant buffer.
    pub fn new<M: GpuMemory>(memory: &mut M, size: u64) -> Result<Self, MemoryError> {
        let size = size.next_multiple_of(UNIFORM_ALIGNMENT);
        Ok(Self {
            buffer: StorageBuffer::new(memory, size, UNIFORM_ALIGNMENT)?,
        })
    }

    /// Capacity in bytes.
    pub const fn size(&self) -> u64 {
        self.buffer.capacity()
    }

    /// The underlying storage buffer.
    pub const fn buffer(&self) -> &StorageBuffer {
        &self.buffer
    }

    /// Overwrites the start of the buffer with `bytes`.
    ///
    /// # Contracts
    /// - requires: `bytes.len() <= self.size()`
    pub fn update<M: GpuMemory>(&self, memory: &mut M, bytes: &[u8]) -> Result<(), MemoryError> {
        requires!(
            bytes.len() as u64 <= self.size(),
            "uniform update exceeds buffer size"
        );
        upload(memory, &self.buffer, 0, bytes)
    }

    /// Writes a matrix at byte offset 0.
    pub fn update_mat4<M: GpuMemory>(
        &self,
        memory: &mut M,
        matrix: &Mat4,
    ) -> Result<(), MemoryError> {
        self.update(memory, &matrix.to_bytes())
    }

    /// Releases the buffer.
    pub fn free<M: GpuMemory>(self, memory: &mut M) {
        self.buffer.free(memory);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::HostArena;

    fn approx(a: [f32; 4], b: [f32; 4]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn identity_is_neutral() {
        let m = Mat4::translation(1.0, 2.0, 3.0);
        assert_eq!(Mat4::IDENTITY.multiply(m), m);
        assert_eq!(m.multiply(Mat4::IDENTITY), m);
    }

    #[test]
    fn rotation_y_quarter_turn_maps_x_to_minus_z() {
        let r = Mat4::rotation_y(std::f32::consts::FRAC_PI_2);
        assert!(approx(
            r.transform([1.0, 0.0, 0.0, 1.0]),
            [0.0, 0.0, -1.0, 1.0]
        ));
    }

    #[test]
    fn perspective_maps_near_to_zero_and_far_to_one() {
        let p = Mat4::perspective_rh_zo(std::f32::consts::FRAC_PI_2, 1.0, 1.0, 10.0);
        let near = p.transform([0.0, 0.0, -1.0, 1.0]);
        let far = p.transform([0.0, 0.0, -10.0, 1.0]);
        assert!((near[2] / near[3]).abs() < 1e-5);
        assert!((far[2] / far[3] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn matrix_bytes_are_column_major() {
        let bytes = Mat4::translation(1.0, 2.0, 3.0).to_bytes();
        let x = f32::from_ne_bytes(bytes[48..52].try_into().unwrap());
        let w = f32::from_ne_bytes(bytes[60..64].try_into().unwrap());
        assert_eq!((x, w), (1.0, 1.0));
    }

    #[test]
    fn uniform_buffer_round_trips_mvp() {
        let mut arena = HostArena::new(1 << 12);
        let uniform = UniformBuffer::new(&mut arena, 64).unwrap();
        assert_eq!(uniform.buffer().alignment(), UNIFORM_ALIGNMENT);
        let mvp = Mat4::translation(0.5, 0.0, -2.0);
        uniform.update_mat4(&mut arena, &mvp).unwrap();
        let bytes = arena.map(&uniform.buffer().allocation()).unwrap();
        assert_eq!(&bytes[..64], &mvp.to_bytes());
    }
}
