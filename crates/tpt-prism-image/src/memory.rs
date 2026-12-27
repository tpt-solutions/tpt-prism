// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Interim GPU memory: the `GpuMemory` trait and a minimal host-side allocator.
//!
//! `tpt-matrix` will implement [`GpuMemory`] later and replace [`HostArena`].
//! The arena keeps its live blocks sorted by offset and never lets two live
//! blocks overlap. That property is the target of the Kani harness at the end
//! of this file.

use tpt_prism_contracts::{ensures, requires};

/// A reserved range of memory, identified by offset and size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allocation {
    offset: u64,
    size: u64,
}

impl Allocation {
    /// Offset of the first byte in the memory pool.
    pub const fn offset(&self) -> u64 {
        self.offset
    }

    /// Length of the allocation in bytes.
    pub const fn size(&self) -> u64 {
        self.size
    }
}

/// Errors returned by memory operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoryError {
    /// Zero-byte allocations are rejected.
    ZeroSize,
    /// Alignment must be a non-zero power of two.
    InvalidAlignment,
    /// No gap in the pool satisfies the request.
    OutOfMemory {
        /// Requested size in bytes.
        requested: u64,
        /// Total pool capacity in bytes.
        capacity: u64,
    },
    /// The allocation is not live in this memory.
    UnknownAllocation,
    /// The memory cannot be mapped to host memory (device-local textures).
    NotMappable,
}

/// Capacity and usage of a memory pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// Total capacity in bytes.
    pub capacity: u64,
    /// Bytes currently reserved by live allocations.
    pub used: u64,
}

/// Memory abstraction that `tpt-prism` allocates through.
pub trait GpuMemory {
    /// Reserves `size` bytes aligned to `alignment`.
    fn allocate(&mut self, size: u64, alignment: u64) -> Result<Allocation, MemoryError>;

    /// Releases an allocation returned by [`GpuMemory::allocate`].
    fn free(&mut self, allocation: Allocation);

    /// Returns the host-visible bytes of a live allocation.
    fn map(&mut self, allocation: &Allocation) -> Result<&mut [u8], MemoryError>;

    /// Reports capacity and current usage.
    fn bounds(&self) -> Bounds;
}

const fn align_up(value: u64, alignment: u64) -> Option<u64> {
    match value.checked_add(alignment - 1) {
        Some(v) => Some(v & !(alignment - 1)),
        None => None,
    }
}

/// Returns the aligned offset for a block of `size` bytes that fits in the
/// gap `[cursor, limit)`, if one exists.
fn fit(cursor: u64, limit: u64, size: u64, alignment: u64) -> Option<u64> {
    let offset = align_up(cursor, alignment)?;
    let end = offset.checked_add(size)?;
    (end <= limit).then_some(offset)
}

/// Bookkeeping for a pool of `capacity` bytes: which ranges are live.
///
/// It stores no bytes, so it can manage host memory and mapped GPU memory alike.
/// Live blocks stay sorted by offset and pairwise disjoint.
#[derive(Debug)]
pub struct RangeAllocator {
    capacity: u64,
    /// Live allocations, sorted by offset and pairwise disjoint.
    live: Vec<Allocation>,
}

impl RangeAllocator {
    /// Creates an empty allocator over `capacity` bytes.
    pub const fn new(capacity: u64) -> Self {
        Self {
            capacity,
            live: Vec::new(),
        }
    }

    /// Pool capacity in bytes.
    pub const fn capacity(&self) -> u64 {
        self.capacity
    }

    /// Finds the first gap that fits, returning its insertion index and offset.
    fn find_gap(&self, size: u64, alignment: u64) -> Option<(usize, u64)> {
        let mut cursor = 0u64;
        for (index, block) in self.live.iter().enumerate() {
            if let Some(offset) = fit(cursor, block.offset, size, alignment) {
                return Some((index, offset));
            }
            cursor = block.offset + block.size;
        }
        fit(cursor, self.capacity, size, alignment).map(|offset| (self.live.len(), offset))
    }

    /// Reserves a range; see [`GpuMemory::allocate`] for the errors.
    pub fn allocate(&mut self, size: u64, alignment: u64) -> Result<Allocation, MemoryError> {
        if size == 0 {
            return Err(MemoryError::ZeroSize);
        }
        if alignment == 0 || !alignment.is_power_of_two() {
            return Err(MemoryError::InvalidAlignment);
        }
        let (index, offset) = self
            .find_gap(size, alignment)
            .ok_or(MemoryError::OutOfMemory {
                requested: size,
                capacity: self.capacity,
            })?;
        let allocation = Allocation { offset, size };
        self.live.insert(index, allocation);

        ensures!(
            self.live
                .windows(2)
                .all(|w| w[0].offset + w[0].size <= w[1].offset),
            "live allocations must stay disjoint and sorted"
        );
        Ok(allocation)
    }

    /// Releases a live range. Freeing an unknown range is a contract violation.
    pub fn free(&mut self, allocation: Allocation) {
        let position = self.live.iter().position(|a| *a == allocation);
        requires!(position.is_some(), "free of an allocation that is not live");
        if let Some(index) = position {
            self.live.remove(index);
        }
    }

    /// `true` if `allocation` is currently live.
    pub fn contains(&self, allocation: &Allocation) -> bool {
        self.live.contains(allocation)
    }

    /// Capacity and usage.
    pub fn bounds(&self) -> Bounds {
        Bounds {
            capacity: self.capacity,
            used: self.live.iter().map(|a| a.size).sum(),
        }
    }
}

/// A host-side pool backed by a `Vec<u8>`. It stands in for VRAM in tests.
#[derive(Debug)]
pub struct HostArena {
    storage: Vec<u8>,
    ranges: RangeAllocator,
}

impl HostArena {
    /// Creates a zeroed pool of `capacity` bytes.
    ///
    /// # Panics
    /// Panics if `capacity` does not fit in `usize`.
    pub fn new(capacity: u64) -> Self {
        let len = usize::try_from(capacity).expect("arena capacity must fit in usize");
        Self {
            storage: vec![0; len],
            ranges: RangeAllocator::new(capacity),
        }
    }
}

impl GpuMemory for HostArena {
    fn allocate(&mut self, size: u64, alignment: u64) -> Result<Allocation, MemoryError> {
        self.ranges.allocate(size, alignment)
    }

    fn free(&mut self, allocation: Allocation) {
        self.ranges.free(allocation);
    }

    fn map(&mut self, allocation: &Allocation) -> Result<&mut [u8], MemoryError> {
        if !self.ranges.contains(allocation) {
            return Err(MemoryError::UnknownAllocation);
        }
        let start = allocation.offset as usize;
        let end = start + allocation.size as usize;
        Ok(&mut self.storage[start..end])
    }

    fn bounds(&self) -> Bounds {
        self.ranges.bounds()
    }
}

/// A buffer reserved from a [`GpuMemory`] pool, with an alignment contract.
#[derive(Debug, PartialEq, Eq)]
pub struct StorageBuffer {
    allocation: Allocation,
    alignment: u64,
}

impl StorageBuffer {
    /// Reserves a buffer of `size` bytes whose upload offsets must be multiples of `alignment`.
    pub fn new<M: GpuMemory>(
        memory: &mut M,
        size: u64,
        alignment: u64,
    ) -> Result<Self, MemoryError> {
        let allocation = memory.allocate(size, alignment)?;
        Ok(Self {
            allocation,
            alignment,
        })
    }

    /// Capacity in bytes.
    pub const fn capacity(&self) -> u64 {
        self.allocation.size
    }

    /// Required alignment of upload offsets.
    pub const fn alignment(&self) -> u64 {
        self.alignment
    }

    /// The underlying allocation.
    pub const fn allocation(&self) -> Allocation {
        self.allocation
    }

    /// Releases the buffer back to `memory`.
    pub fn free<M: GpuMemory>(self, memory: &mut M) {
        memory.free(self.allocation);
    }
}

/// Copies `data` into `buffer` starting at `offset`.
///
/// # Contracts
/// - requires: `offset + data.len() <= buffer.capacity()`
/// - requires: `offset % buffer.alignment() == 0`
/// - ensures: the buffer bytes at `offset..offset + data.len()` equal `data`
///
/// The contracts are checked in debug builds. Release builds rely on the
/// bounds-checked slice below, so an out-of-range write panics rather than
/// corrupting memory.
pub fn upload<M: GpuMemory>(
    memory: &mut M,
    buffer: &StorageBuffer,
    offset: u64,
    data: &[u8],
) -> Result<(), MemoryError> {
    let len = data.len() as u64;
    requires!(
        offset
            .checked_add(len)
            .is_some_and(|end| end <= buffer.capacity()),
        "upload exceeds buffer capacity"
    );
    requires!(
        offset % buffer.alignment() == 0,
        "upload offset violates buffer alignment"
    );

    let region = memory.map(&buffer.allocation())?;
    let start = offset as usize;
    let end = start + data.len();
    region[start..end].copy_from_slice(data);

    ensures!(region[start..end] == *data, "upload postcondition failed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocations_are_aligned_and_disjoint() {
        let mut arena = HostArena::new(256);
        let a = arena.allocate(10, 4).unwrap();
        let b = arena.allocate(10, 16).unwrap();
        assert_eq!(a.offset(), 0);
        assert_eq!(b.offset() % 16, 0);
        assert!(a.offset() + a.size() <= b.offset());
    }

    #[test]
    fn reports_out_of_memory() {
        let mut arena = HostArena::new(32);
        arena.allocate(24, 1).unwrap();
        assert_eq!(
            arena.allocate(16, 1),
            Err(MemoryError::OutOfMemory {
                requested: 16,
                capacity: 32
            })
        );
    }

    #[test]
    fn rejects_zero_size_and_bad_alignment() {
        let mut arena = HostArena::new(32);
        assert_eq!(arena.allocate(0, 1), Err(MemoryError::ZeroSize));
        assert_eq!(arena.allocate(4, 3), Err(MemoryError::InvalidAlignment));
        assert_eq!(arena.allocate(4, 0), Err(MemoryError::InvalidAlignment));
    }

    #[test]
    fn freed_space_is_reused() {
        let mut arena = HostArena::new(64);
        let a = arena.allocate(32, 1).unwrap();
        arena.allocate(32, 1).unwrap();
        arena.free(a);
        let c = arena.allocate(32, 1).unwrap();
        assert_eq!(c.offset(), 0);
        assert_eq!(
            arena.bounds(),
            Bounds {
                capacity: 64,
                used: 64
            }
        );
    }

    #[test]
    fn upload_round_trips_bytes() {
        let mut arena = HostArena::new(128);
        let buffer = StorageBuffer::new(&mut arena, 64, 4).unwrap();
        let payload = [1u8, 2, 3, 4, 5, 6, 7, 8];
        upload(&mut arena, &buffer, 16, &payload).unwrap();
        let bytes = arena.map(&buffer.allocation()).unwrap();
        assert_eq!(&bytes[16..24], &payload);
        assert_eq!(&bytes[0..16], &[0u8; 16]);
    }

    #[test]
    fn map_rejects_freed_allocation() {
        let mut arena = HostArena::new(32);
        let a = arena.allocate(8, 1).unwrap();
        arena.free(a);
        assert_eq!(arena.map(&a), Err(MemoryError::UnknownAllocation));
    }
}

#[cfg(kani)]
mod verification {
    use super::*;

    /// For any two allocation requests within a 64-byte pool, the arena never
    /// returns overlapping regions and never returns a region past the pool end.
    #[kani::proof]
    #[kani::unwind(4)]
    fn allocations_never_overlap() {
        let mut arena = HostArena::new(64);
        // Reserve both slots up front. Without this the solver must also model
        // the list reallocating, and runs out of memory or time.
        arena.ranges.live.reserve(2);
        let size_a: u64 = kani::any();
        let size_b: u64 = kani::any();
        let align_exp: u32 = kani::any();
        kani::assume(size_a <= 64 && size_b <= 64);
        kani::assume(align_exp < 4);
        let alignment = 1u64 << align_exp;

        let first = arena.allocate(size_a, alignment);
        let second = arena.allocate(size_b, alignment);
        if let (Ok(a), Ok(b)) = (first, second) {
            kani::assert(a.offset + a.size <= 64, "first block in bounds");
            kani::assert(b.offset + b.size <= 64, "second block in bounds");
            kani::assert(
                a.offset + a.size <= b.offset || b.offset + b.size <= a.offset,
                "blocks overlap",
            );
        }
    }
}
