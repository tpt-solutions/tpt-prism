// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! DX12 device: adapter, queue, descriptor heaps, memory and the registry of
//! native objects.
//!
//! Buffers are views into one upload-heap resource (the memory block), keyed by
//! allocation. Textures are committed default-heap resources. Each pipeline gets
//! a root signature with one descriptor table per bind-group set and resource
//! class; each bind group is a contiguous descriptor block in a shader-visible
//! heap, with entries in layout order.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::rc::Rc;

use tpt_prism_contracts::{ensures, requires};
use tpt_prism_image::memory::{
    Allocation, Bounds, GpuMemory, MemoryError, RangeAllocator, StorageBuffer,
};
use tpt_prism_image::{Format, SubresourceRange, Texture, TextureDesc};
use tpt_prism_pipeline::bindings::{BindGroup, BindGroupLayout, BindingResource, BindingType};
use tpt_prism_pipeline::{
    BlendState, CompareOp, CullMode, DepthStencilState, Framebuffer, FrontFace, GraphicsPipeline,
    RenderPass, VertexFormat,
};
use tpt_prism_surface::WindowHandle;
use windows::core::{Interface, PCSTR, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Graphics::Direct3D::{ID3DBlob, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
    DXGI_FORMAT_D32_FLOAT, DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT,
    DXGI_FORMAT_R32G32B32_FLOAT, DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_R32_FLOAT,
    DXGI_FORMAT_R32_TYPELESS, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
    DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, IDXGIAdapter1, IDXGIFactory4, DXGI_ADAPTER_FLAG_SOFTWARE,
    DXGI_CREATE_FACTORY_FLAGS,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};

use crate::GpuError;

/// Shader-visible CBV/SRV/UAV descriptors for bind groups.
const SRV_DESCRIPTORS: u32 = 1024;
/// Shader-visible sampler descriptors.
const SAMPLER_DESCRIPTORS: u32 = 256;
/// Depth-stencil views for offscreen framebuffers. Not shader-visible.
const DSV_DESCRIPTORS: u32 = 64;
/// Uniform buffers must be bound at 256-byte alignment and sized in 256-byte units.
const UNIFORM_ALIGNMENT: u64 = 256;
/// Copy offsets into a buffer used as a texture source must be 512-byte aligned.
const PLACEMENT_ALIGNMENT: u64 = 512;

/// Maps a DX12 call failure to [`GpuError::Native`].
pub(crate) fn hr(call: &'static str) -> impl Fn(windows::core::Error) -> GpuError {
    move |e| GpuError::Native {
        call,
        code: e.code().0,
    }
}

pub(crate) fn dxgi_format(format: Format) -> Result<DXGI_FORMAT, GpuError> {
    Ok(match format {
        Format::Rgba8Unorm => DXGI_FORMAT_R8G8B8A8_UNORM,
        Format::Rgba8UnormSrgb => DXGI_FORMAT_R8G8B8A8_UNORM_SRGB,
        Format::Bgra8Unorm => DXGI_FORMAT_B8G8R8A8_UNORM,
        Format::Bgra8UnormSrgb => DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
        Format::Rgba16Float => DXGI_FORMAT_R16G16B16A16_FLOAT,
        Format::Rgba32Float => DXGI_FORMAT_R32G32B32A32_FLOAT,
        Format::Depth32Float | Format::Depth24UnormStencil8 => {
            return Err(GpuError::Unsupported("depth formats on DX12"))
        }
    })
}

fn dxgi_vertex_format(format: VertexFormat) -> DXGI_FORMAT {
    match format {
        VertexFormat::Float32 => DXGI_FORMAT_R32_FLOAT,
        VertexFormat::Float32x2 => DXGI_FORMAT_R32G32_FLOAT,
        VertexFormat::Float32x3 => DXGI_FORMAT_R32G32B32_FLOAT,
        VertexFormat::Float32x4 => DXGI_FORMAT_R32G32B32A32_FLOAT,
        VertexFormat::Unorm8x4 => DXGI_FORMAT_R8G8B8A8_UNORM,
    }
}

/// CPU handle of descriptor `index` in a heap.
pub(crate) fn cpu_handle(
    heap: &ID3D12DescriptorHeap,
    index: u32,
    increment: u32,
) -> D3D12_CPU_DESCRIPTOR_HANDLE {
    // SAFETY: the heap is alive; the handle is only read.
    let start = unsafe { heap.GetCPUDescriptorHandleForHeapStart() };
    D3D12_CPU_DESCRIPTOR_HANDLE {
        ptr: start.ptr + index as usize * increment as usize,
    }
}

/// GPU handle of descriptor `index` in a shader-visible heap.
fn gpu_handle(
    heap: &ID3D12DescriptorHeap,
    index: u32,
    increment: u32,
) -> D3D12_GPU_DESCRIPTOR_HANDLE {
    // SAFETY: the heap is alive and shader-visible; the handle is only read.
    let start = unsafe { heap.GetGPUDescriptorHandleForHeapStart() };
    D3D12_GPU_DESCRIPTOR_HANDLE {
        ptr: start.ptr + index as u64 * increment as u64,
    }
}

/// Builds a transition barrier for `resource`. Release it with [`release_barrier`].
pub(crate) fn transition(
    resource: &ID3D12Resource,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                pResource: ManuallyDrop::new(Some(resource.clone())),
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: before,
                StateAfter: after,
            }),
        },
    }
}

/// Drops the reference a [`transition`] barrier holds on its resource.
pub(crate) fn release_barrier(mut barrier: D3D12_RESOURCE_BARRIER) {
    // SAFETY: `transition` is the only constructor, and it writes the `Transition` variant.
    let transition = unsafe { &mut barrier.Anonymous.Transition };
    let resource = std::mem::replace(&mut transition.pResource, ManuallyDrop::new(None));
    drop(ManuallyDrop::into_inner(resource));
}

/// Allocates `count` consecutive descriptors from a bump cursor.
fn alloc_descriptors(cursor: &Cell<u32>, capacity: u32, count: u32) -> Result<u32, GpuError> {
    let start = cursor.get();
    if count > capacity - start {
        return Err(GpuError::Unsupported("descriptor heap is full"));
    }
    cursor.set(start + count);
    ensures!(
        cursor.get() <= capacity,
        "descriptor cursor must stay inside the heap"
    );
    Ok(start)
}

/// True for depth attachment formats, which use typeless resources on DX12.
fn is_depth(format: Format) -> bool {
    matches!(format, Format::Depth32Float)
}

/// The shader resource view of a texture. Depth textures are typeless, so their
/// view names `R32_FLOAT` explicitly; other textures use the default view.
fn srv_desc(format: Format) -> Option<D3D12_SHADER_RESOURCE_VIEW_DESC> {
    is_depth(format).then_some(D3D12_SHADER_RESOURCE_VIEW_DESC {
        Format: DXGI_FORMAT_R32_FLOAT,
        ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
        Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
        Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D12_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
                PlaneSlice: 0,
                ResourceMinLODClamp: 0.0,
            },
        },
    })
}

fn create_heap(
    device: &ID3D12Device,
    ty: D3D12_DESCRIPTOR_HEAP_TYPE,
    count: u32,
) -> Result<ID3D12DescriptorHeap, GpuError> {
    let desc = D3D12_DESCRIPTOR_HEAP_DESC {
        Type: ty,
        NumDescriptors: count,
        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
        NodeMask: 0,
    };
    // SAFETY: the description is complete.
    unsafe { device.CreateDescriptorHeap(&desc) }.map_err(hr("CreateDescriptorHeap"))
}

/// Picks the first hardware adapter that can create a D3D12 device.
fn create_device(factory: &IDXGIFactory4) -> Result<(String, ID3D12Device), GpuError> {
    let mut index = 0;
    // SAFETY: the factory is alive; enumeration stops at the first error.
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(index) } {
        index += 1;
        let desc = unsafe { adapter.GetDesc1() }.map_err(hr("IDXGIAdapter1::GetDesc1"))?;
        if (desc.Flags as i32) & DXGI_ADAPTER_FLAG_SOFTWARE.0 != 0 {
            continue;
        }
        let mut device: Option<ID3D12Device> = None;
        // SAFETY: the adapter is alive; the out pointer is valid.
        let created = unsafe {
            D3D12CreateDevice(
                &adapter as &IDXGIAdapter1,
                D3D_FEATURE_LEVEL_11_0,
                &mut device,
            )
        };
        if created.is_ok() {
            if let Some(device) = device {
                let name = String::from_utf16_lossy(&desc.Description)
                    .trim_end_matches('\0')
                    .to_string();
                return Ok((name, device));
            }
        }
    }
    Err(GpuError::NoSuitableAdapter)
}

/// The upload-heap resource that backs all buffers, persistently mapped.
pub(crate) struct MemoryBlock {
    pub(crate) resource: ID3D12Resource,
    pub(crate) mapped: *mut u8,
    pub(crate) gpu_base: u64,
    pub(crate) ranges: RefCell<RangeAllocator>,
    pub(crate) capacity: u64,
}

/// Handle to the device memory block. Implements [`GpuMemory`].
#[derive(Clone)]
pub struct Dx12Memory(pub(crate) Rc<MemoryBlock>);

impl GpuMemory for Dx12Memory {
    fn allocate(&mut self, size: u64, alignment: u64) -> Result<Allocation, MemoryError> {
        self.0.ranges.borrow_mut().allocate(size, alignment)
    }

    fn free(&mut self, allocation: Allocation) {
        self.0.ranges.borrow_mut().free(allocation);
    }

    fn map(&mut self, allocation: &Allocation) -> Result<&mut [u8], MemoryError> {
        if !self.0.ranges.borrow().contains(allocation) {
            return Err(MemoryError::UnknownAllocation);
        }
        let capacity = self.0.capacity;
        requires!(
            allocation
                .offset()
                .checked_add(allocation.size())
                .is_some_and(|end| end <= capacity),
            "mapped range must lie inside the memory block"
        );
        // SAFETY: `mapped` points at a live mapping of `capacity` bytes, and the
        // allocation is live, so the range lies inside the mapping and is not
        // handed out twice through this allocator.
        let region = unsafe {
            std::slice::from_raw_parts_mut(
                self.0.mapped.add(allocation.offset() as usize),
                allocation.size() as usize,
            )
        };
        ensures!(
            region.len() as u64 == allocation.size(),
            "mapped slice must cover exactly the allocation"
        );
        Ok(region)
    }

    fn bounds(&self) -> Bounds {
        self.0.ranges.borrow().bounds()
    }
}

/// A render pass known to the device.
pub(crate) struct RenderPassEntry {
    pub(crate) clear: [f32; 4],
    pub(crate) format: DXGI_FORMAT,
    pub(crate) color_count: usize,
    /// Whether the pass has a depth attachment (always `DXGI_FORMAT_D32_FLOAT`).
    pub(crate) has_depth: bool,
    /// Depth cleared by a `LoadOp::Clear` depth attachment.
    pub(crate) clear_depth: f32,
}

/// Root parameter indices of one bind-group set. `None` when the layout has no
/// entries of that class.
#[derive(Clone, Copy)]
pub(crate) struct SetParams {
    pub(crate) resources: Option<u32>,
    pub(crate) samplers: Option<u32>,
}

/// A pipeline known to the device.
pub(crate) struct PipelineEntry {
    pub(crate) pso: ID3D12PipelineState,
    pub(crate) root: ID3D12RootSignature,
    pub(crate) viewport: D3D12_VIEWPORT,
    pub(crate) scissor: windows::Win32::Foundation::RECT,
    /// Vertex stride per input slot.
    pub(crate) strides: Vec<(u32, u32)>,
    pub(crate) sets: Vec<SetParams>,
}

/// A texture known to the device.
pub(crate) struct TextureEntry {
    pub(crate) resource: ID3D12Resource,
    pub(crate) desc: TextureDesc,
    /// State the resource is in after the last command recorded for it.
    pub(crate) state: Cell<D3D12_RESOURCE_STATES>,
}

/// An offscreen framebuffer: the depth-stencil view of a texture.
pub(crate) struct FramebufferEntry {
    pub(crate) dsv: D3D12_CPU_DESCRIPTOR_HANDLE,
    /// Key `(offset, size)` of the texture the view refers to.
    pub(crate) target: (u64, u64),
}

/// Descriptor blocks of a bind group, if the layout has such entries.
pub(crate) struct BindGroupEntry {
    pub(crate) resources: Option<D3D12_GPU_DESCRIPTOR_HANDLE>,
    pub(crate) samplers: Option<D3D12_GPU_DESCRIPTOR_HANDLE>,
}

/// Native objects, keyed by the ids and allocation ranges that commands use.
#[derive(Default)]
pub(crate) struct Registry {
    pub(crate) render_passes: HashMap<u64, RenderPassEntry>,
    pub(crate) pipelines: HashMap<u64, PipelineEntry>,
    /// Keyed by allocation `(offset, size)`; the bytes live in the memory block.
    pub(crate) buffers: HashSet<(u64, u64)>,
    /// Keyed by allocation `(offset, size)`.
    pub(crate) textures: HashMap<(u64, u64), TextureEntry>,
    /// Keyed by the framebuffer's content id.
    pub(crate) framebuffers: HashMap<u64, FramebufferEntry>,
    pub(crate) bind_groups: HashMap<u64, BindGroupEntry>,
}

/// A DX12 device bound to one window.
pub struct Dx12Device {
    pub(crate) factory: IDXGIFactory4,
    pub(crate) device: ID3D12Device,
    pub(crate) queue: ID3D12CommandQueue,
    pub(crate) fence: ID3D12Fence,
    fence_event: HANDLE,
    /// Last value signalled on `fence`.
    fence_value: Cell<u64>,
    pub(crate) hwnd: usize,
    adapter_name: String,
    pub(crate) srv_heap: ID3D12DescriptorHeap,
    pub(crate) sampler_heap: ID3D12DescriptorHeap,
    srv_cursor: Cell<u32>,
    sampler_cursor: Cell<u32>,
    pub(crate) srv_increment: u32,
    pub(crate) sampler_increment: u32,
    /// Depth-stencil views of offscreen framebuffers. Not shader-visible.
    pub(crate) dsv_heap: ID3D12DescriptorHeap,
    dsv_cursor: Cell<u32>,
    pub(crate) dsv_increment: u32,
    pub(crate) memory: Rc<MemoryBlock>,
    pub(crate) registry: RefCell<Registry>,
}

impl Dx12Device {
    /// Creates a device, queue, descriptor heaps and a `memory_bytes` upload block
    /// for `window`.
    ///
    /// # Errors
    /// Fails if the window is not a Win32 window, no hardware adapter supports
    /// D3D12 feature level 11_0, or a native call fails.
    pub fn new(window: WindowHandle, memory_bytes: u64) -> Result<Rc<Self>, GpuError> {
        let hwnd = match window {
            WindowHandle::Win32 { hwnd, .. } => hwnd,
            _ => return Err(GpuError::Unsupported("DX12 needs a Win32 window")),
        };
        if memory_bytes == 0 {
            return Err(GpuError::Binding("memory block must not be empty"));
        }
        // SAFETY: no preconditions; flags are zero.
        let factory: IDXGIFactory4 = unsafe { CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)) }
            .map_err(hr("CreateDXGIFactory2"))?;
        let (adapter_name, device) = create_device(&factory)?;

        let queue_desc = D3D12_COMMAND_QUEUE_DESC {
            Type: D3D12_COMMAND_LIST_TYPE_DIRECT,
            ..Default::default()
        };
        // SAFETY: the description is complete.
        let queue: ID3D12CommandQueue =
            unsafe { device.CreateCommandQueue(&queue_desc) }.map_err(hr("CreateCommandQueue"))?;
        // SAFETY: no pointers are passed.
        let fence: ID3D12Fence =
            unsafe { device.CreateFence(0, D3D12_FENCE_FLAG_NONE) }.map_err(hr("CreateFence"))?;
        // SAFETY: default security, auto-reset, unnamed event.
        let fence_event = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
            .map_err(hr("CreateEventW"))?;

        let srv_heap = create_heap(
            &device,
            D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
            SRV_DESCRIPTORS,
        )?;
        let sampler_heap = create_heap(
            &device,
            D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER,
            SAMPLER_DESCRIPTORS,
        )?;
        let dsv_heap = {
            let desc = D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
                NumDescriptors: DSV_DESCRIPTORS,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
                NodeMask: 0,
            };
            // SAFETY: the description is complete.
            unsafe { device.CreateDescriptorHeap(&desc) }
                .map_err(hr("CreateDescriptorHeap (DSV)"))?
        };
        // SAFETY: plain query.
        let dsv_increment =
            unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_DSV) };
        // SAFETY: plain query.
        let srv_increment = unsafe {
            device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV)
        };
        let sampler_increment =
            unsafe { device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER) };

        let heap_props = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_UPLOAD,
            ..Default::default()
        };
        let buffer_desc = buffer_desc(memory_bytes);
        let mut upload: Option<ID3D12Resource> = None;
        // SAFETY: the descriptions are complete; the out pointer is valid.
        unsafe {
            device.CreateCommittedResource(
                &heap_props,
                D3D12_HEAP_FLAG_NONE,
                &buffer_desc,
                D3D12_RESOURCE_STATE_GENERIC_READ,
                None,
                &mut upload,
            )
        }
        .map_err(hr("CreateCommittedResource (upload block)"))?;
        let resource = upload.ok_or(GpuError::Unsupported("driver returned no upload block"))?;

        let mut mapped: *mut c_void = std::ptr::null_mut();
        // SAFETY: the resource is a mappable upload buffer; a null read range
        // promises the CPU will not read the mapped bytes back.
        unsafe { resource.Map(0, None, Some(&mut mapped)) }.map_err(hr("ID3D12Resource::Map"))?;
        // SAFETY: plain query on a live buffer.
        let gpu_base = unsafe { resource.GetGPUVirtualAddress() };
        let memory = Rc::new(MemoryBlock {
            resource,
            mapped: mapped.cast(),
            gpu_base,
            ranges: RefCell::new(RangeAllocator::new(memory_bytes)),
            capacity: memory_bytes,
        });

        Ok(Rc::new(Self {
            factory,
            device,
            queue,
            fence,
            fence_event,
            fence_value: Cell::new(0),
            hwnd,
            adapter_name,
            srv_heap,
            sampler_heap,
            srv_cursor: Cell::new(0),
            sampler_cursor: Cell::new(0),
            srv_increment,
            sampler_increment,
            dsv_heap,
            dsv_cursor: Cell::new(0),
            dsv_increment,
            memory,
            registry: RefCell::new(Registry::default()),
        }))
    }

    /// The memory block, for allocating buffer ranges.
    pub fn memory(&self) -> Dx12Memory {
        Dx12Memory(self.memory.clone())
    }

    /// Name of the adapter, for diagnostics.
    pub fn adapter_name(&self) -> &str {
        &self.adapter_name
    }

    /// Signals the next fence value on the queue and returns it.
    pub(crate) fn signal(&self) -> Result<u64, GpuError> {
        let value = self.fence_value.get() + 1;
        // SAFETY: the queue and fence belong to this device.
        unsafe { self.queue.Signal(&self.fence, value) }
            .map_err(hr("ID3D12CommandQueue::Signal"))?;
        self.fence_value.set(value);
        Ok(value)
    }

    /// Blocks until the GPU has finished every submission up to `value`.
    pub(crate) fn wait_for(&self, value: u64) -> Result<(), GpuError> {
        // SAFETY: plain query.
        if unsafe { self.fence.GetCompletedValue() } >= value {
            return Ok(());
        }
        // SAFETY: the event is ours until Drop closes it.
        unsafe { self.fence.SetEventOnCompletion(value, self.fence_event) }
            .map_err(hr("ID3D12Fence::SetEventOnCompletion"))?;
        // SAFETY: waits on our own event handle.
        unsafe { WaitForSingleObject(self.fence_event, INFINITE) };
        Ok(())
    }

    /// Blocks until the GPU is idle.
    pub(crate) fn wait_idle(&self) -> Result<(), GpuError> {
        let value = self.signal()?;
        self.wait_for(value)
    }

    /// Records commands on a fresh list, runs them and waits for completion.
    pub(crate) fn run_now(
        &self,
        record: impl FnOnce(&ID3D12GraphicsCommandList) -> Result<(), GpuError>,
    ) -> Result<(), GpuError> {
        // SAFETY: the device is alive; the list is closed before it is executed.
        let allocator: ID3D12CommandAllocator = unsafe {
            self.device
                .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
        }
        .map_err(hr("CreateCommandAllocator"))?;
        let list: ID3D12GraphicsCommandList = unsafe {
            self.device.CreateCommandList(
                0,
                D3D12_COMMAND_LIST_TYPE_DIRECT,
                &allocator,
                None::<&ID3D12PipelineState>,
            )
        }
        .map_err(hr("CreateCommandList"))?;
        record(&list)?;
        // SAFETY: recording is finished.
        unsafe { list.Close() }.map_err(hr("ID3D12GraphicsCommandList::Close"))?;
        let lists = [Some(
            list.cast::<ID3D12CommandList>()
                .map_err(hr("ID3D12GraphicsCommandList::cast"))?,
        )];
        // SAFETY: the list is closed and its allocator lives until the wait below.
        unsafe { self.queue.ExecuteCommandLists(&lists) };
        self.wait_idle()
    }

    /// Registers a render pass. Supports one colour attachment and, optionally,
    /// one `Depth32Float` attachment.
    ///
    /// # Errors
    /// Fails for multiple colour attachments or any other depth format.
    pub fn register_render_pass(&self, pass: &RenderPass<'_>) -> Result<(), GpuError> {
        // Ids are content hashes, so a registered id is the same description again.
        if self
            .registry
            .borrow()
            .render_passes
            .contains_key(&pass.id())
        {
            return Ok(());
        }
        let desc = pass.desc();
        // A depth-only pass (no colour) is allowed; its format is DXGI_FORMAT_UNKNOWN.
        let (format, color_count) = match desc.color_attachments.as_slice() {
            [] => (DXGI_FORMAT_UNKNOWN, 0),
            [color] => (dxgi_format(color.format)?, 1),
            _ => {
                return Err(GpuError::Unsupported(
                    "DX12 passes need at most one colour attachment",
                ))
            }
        };
        let has_depth = match desc.depth_attachment {
            None => false,
            Some(depth) if depth.format == Format::Depth32Float => true,
            Some(_) => return Err(GpuError::Unsupported("DX12 depth must be Depth32Float")),
        };
        self.registry.borrow_mut().render_passes.insert(
            pass.id(),
            RenderPassEntry {
                clear: desc.clear_color,
                format,
                color_count,
                has_depth,
                clear_depth: desc.clear_depth,
            },
        );
        Ok(())
    }

    /// Registers a storage buffer's range. The bytes already live in the memory block.
    ///
    /// # Errors
    /// Fails if the range is outside the memory block or misaligned.
    pub fn register_buffer(&self, buffer: &StorageBuffer) -> Result<(), GpuError> {
        let allocation = buffer.allocation();
        if allocation.offset() % buffer.alignment() != 0 {
            return Err(GpuError::Binding("allocation offset violates alignment"));
        }
        if allocation.offset() + allocation.size() > self.memory.capacity {
            return Err(GpuError::Binding(
                "allocation lies outside the memory block",
            ));
        }
        self.registry
            .borrow_mut()
            .buffers
            .insert((allocation.offset(), allocation.size()));
        Ok(())
    }

    /// Bytes the driver needs for a texture described by `desc`. DX12 commits each
    /// texture as its own resource, so the texel count is enough and this returns 0
    /// (no extra storage). Same signature as the Vulkan device.
    ///
    /// # Errors
    /// Never fails on DX12.
    pub fn texture_bytes(&self, _desc: &TextureDesc) -> Result<u64, GpuError> {
        Ok(0)
    }

    /// Registers a texture: creates its committed resource in `COPY_DEST` state.
    ///
    /// # Errors
    /// Fails for unsupported formats or if the resource cannot be created.
    pub fn register_texture(&self, texture: &Texture) -> Result<(), GpuError> {
        let allocation = texture.allocation();
        let key = (allocation.offset(), allocation.size());
        if self.registry.borrow().textures.contains_key(&key) {
            return Ok(());
        }
        let desc = texture.desc();
        // Depth textures are typeless so one resource can be a depth-stencil view
        // (D32_FLOAT) and a shader resource (R32_FLOAT).
        let depth = is_depth(desc.format);
        let resource_desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: desc.width as u64,
            Height: desc.height,
            DepthOrArraySize: desc.array_layers as u16,
            MipLevels: desc.mip_levels as u16,
            Format: if depth {
                DXGI_FORMAT_R32_TYPELESS
            } else {
                dxgi_format(desc.format)?
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
            Flags: if depth {
                D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL
            } else {
                D3D12_RESOURCE_FLAG_NONE
            },
            ..Default::default()
        };
        let heap_props = D3D12_HEAP_PROPERTIES {
            Type: D3D12_HEAP_TYPE_DEFAULT,
            ..Default::default()
        };
        // Colour textures wait for their upload (COPY_DEST); depth textures start as depth targets.
        let initial = if depth {
            D3D12_RESOURCE_STATE_DEPTH_WRITE
        } else {
            D3D12_RESOURCE_STATE_COPY_DEST
        };
        let mut resource: Option<ID3D12Resource> = None;
        // SAFETY: the descriptions are complete; the out pointer is valid.
        unsafe {
            self.device.CreateCommittedResource(
                &heap_props,
                D3D12_HEAP_FLAG_NONE,
                &resource_desc,
                initial,
                None,
                &mut resource,
            )
        }
        .map_err(hr("CreateCommittedResource (texture)"))?;
        let resource = resource.ok_or(GpuError::Unsupported("driver returned no texture"))?;
        self.registry.borrow_mut().textures.insert(
            key,
            TextureEntry {
                resource,
                desc,
                state: Cell::new(initial),
            },
        );
        Ok(())
    }

    /// Registers an offscreen framebuffer: a depth-only pass writing one depth texture.
    /// Ids are content hashes, so a registered framebuffer is kept, not created again.
    ///
    /// # Errors
    /// Fails if the pass is not depth-only, the view's texture is not a registered
    /// `Depth32Float` texture, or the depth-stencil view cannot be created.
    pub fn register_framebuffer(
        &self,
        framebuffer: &Framebuffer<'_, '_>,
        pass: &RenderPass<'_>,
    ) -> Result<(), GpuError> {
        if self
            .registry
            .borrow()
            .framebuffers
            .contains_key(&framebuffer.id())
        {
            return Ok(());
        }
        let [view] = framebuffer.views() else {
            return Err(GpuError::Unsupported(
                "DX12 offscreen framebuffers take one depth view",
            ));
        };
        let allocation = view.texture().allocation();
        let key = (allocation.offset(), allocation.size());
        let resource = {
            let reg = self.registry.borrow();
            let pass_entry = reg
                .render_passes
                .get(&pass.id())
                .ok_or(GpuError::NotRegistered {
                    kind: "render pass",
                })?;
            if !pass_entry.has_depth || pass_entry.color_count != 0 {
                return Err(GpuError::Unsupported(
                    "DX12 offscreen passes must be depth-only",
                ));
            }
            let tex = reg
                .textures
                .get(&key)
                .ok_or(GpuError::NotRegistered { kind: "texture" })?;
            if tex.desc.format != Format::Depth32Float {
                return Err(GpuError::Unsupported(
                    "DX12 offscreen target must be Depth32Float",
                ));
            }
            tex.resource.clone()
        };
        let slot = alloc_descriptors(&self.dsv_cursor, DSV_DESCRIPTORS, 1)?;
        let dsv = cpu_handle(&self.dsv_heap, slot, self.dsv_increment);
        let dsv_desc = D3D12_DEPTH_STENCIL_VIEW_DESC {
            Format: DXGI_FORMAT_D32_FLOAT,
            ViewDimension: D3D12_DSV_DIMENSION_TEXTURE2D,
            Flags: D3D12_DSV_FLAG_NONE,
            Anonymous: D3D12_DEPTH_STENCIL_VIEW_DESC_0 {
                Texture2D: D3D12_TEX2D_DSV { MipSlice: 0 },
            },
        };
        // SAFETY: the resource is alive and registered; the descriptor is in the DSV heap.
        unsafe {
            self.device
                .CreateDepthStencilView(&resource, Some(&dsv_desc), dsv)
        };
        self.registry
            .borrow_mut()
            .framebuffers
            .insert(framebuffer.id(), FramebufferEntry { dsv, target: key });
        Ok(())
    }

    /// Copies tightly packed texels from `staging` into the texture's mip 0 and
    /// moves it to `PIXEL_SHADER_RESOURCE`. Call once per texture.
    ///
    /// # Errors
    /// Fails if either resource is unregistered, the staging range is too small or
    /// misaligned, or the texture rows are not a driver-compatible pitch.
    pub fn upload_texture(
        &self,
        texture: &Texture,
        staging: &StorageBuffer,
    ) -> Result<(), GpuError> {
        let image_key = (texture.allocation().offset(), texture.allocation().size());
        let staging_alloc = staging.allocation();
        let staging_key = (staging_alloc.offset(), staging_alloc.size());
        let (texture_resource, desc) = {
            let reg = self.registry.borrow();
            if !reg.buffers.contains(&staging_key) {
                return Err(GpuError::NotRegistered {
                    kind: "staging buffer",
                });
            }
            let entry = reg
                .textures
                .get(&image_key)
                .ok_or(GpuError::NotRegistered { kind: "texture" })?;
            (entry.resource.clone(), entry.desc)
        };
        if staging_alloc.offset() % PLACEMENT_ALIGNMENT != 0 {
            return Err(GpuError::Binding("staging offset must be 512-byte aligned"));
        }
        // SAFETY: the resource is alive; the description is read only.
        let resource_desc = unsafe { texture_resource.GetDesc() };
        let mut footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default();
        let mut total = 0u64;
        // SAFETY: one subresource; the out pointers are valid for one element each.
        unsafe {
            self.device.GetCopyableFootprints(
                &resource_desc,
                0,
                1,
                0,
                Some(&mut footprint),
                None,
                None,
                Some(&mut total),
            )
        };
        let tight_row = desc.width as u64 * desc.format.bytes_per_texel();
        if footprint.Footprint.RowPitch as u64 != tight_row {
            return Err(GpuError::Unsupported(
                "texture rows must already be 256-byte pitched (choose a width that is a multiple of 64 texels for 4-byte formats)",
            ));
        }
        if total > staging_alloc.size() {
            return Err(GpuError::Binding(
                "staging range is smaller than the texture",
            ));
        }

        let memory_resource = self.memory.resource.clone();
        self.run_now(|list| {
            let dst = D3D12_TEXTURE_COPY_LOCATION {
                pResource: ManuallyDrop::new(Some(texture_resource.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    SubresourceIndex: 0,
                },
            };
            let src = D3D12_TEXTURE_COPY_LOCATION {
                pResource: ManuallyDrop::new(Some(memory_resource.clone())),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: staging_alloc.offset(),
                        ..footprint
                    },
                },
            };
            // SAFETY: both locations and the list are valid; the barrier is released below.
            unsafe {
                list.CopyTextureRegion(&dst, 0, 0, 0, &src, None);
            }
            let barrier = transition(
                &texture_resource,
                D3D12_RESOURCE_STATE_COPY_DEST,
                D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
            );
            // SAFETY: the list is recording.
            unsafe { list.ResourceBarrier(std::slice::from_ref(&barrier)) };
            release_barrier(barrier);
            let mut dst = dst;
            let mut src = src;
            // SAFETY: the copy locations hold the only references we added; release them.
            unsafe {
                ManuallyDrop::drop(&mut dst.pResource);
                ManuallyDrop::drop(&mut src.pResource);
            }
            Ok(())
        })?;
        if let Some(entry) = self.registry.borrow().textures.get(&image_key) {
            entry.state.set(D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE);
        }
        Ok(())
    }

    /// Registers a pipeline: root signature, pipeline state object and viewport.
    ///
    /// # Errors
    /// Fails on stencil state (not yet supported on DX12), a missing render pass,
    /// missing DXIL, or a driver rejection of the root signature or state.
    pub fn register_pipeline(&self, pipeline: &GraphicsPipeline<'_>) -> Result<(), GpuError> {
        if self
            .registry
            .borrow()
            .pipelines
            .contains_key(&pipeline.id())
        {
            return Ok(());
        }
        let desc = pipeline.desc();
        if desc.depth_stencil.is_some_and(|ds| ds.stencil.is_some()) {
            return Err(GpuError::Unsupported("stencil state on DX12"));
        }
        if desc.vertex_shader.dxil.is_empty() || desc.fragment_shader.dxil.is_empty() {
            return Err(GpuError::Unsupported("shader has no DXIL"));
        }
        let (format, has_depth) = {
            let reg = self.registry.borrow();
            let entry = reg.render_passes.get(&pipeline.render_pass_id()).ok_or(
                GpuError::NotRegistered {
                    kind: "render pass",
                },
            )?;
            (entry.format, entry.has_depth)
        };

        // One table per (set, class). Ranges use the binding as register number and
        // the position among entries of that class as table offset, which matches
        // the descriptor block a bind group writes.
        let mut tables: Vec<Vec<D3D12_DESCRIPTOR_RANGE>> = Vec::new();
        let mut sets = Vec::new();
        for layout in &desc.bind_group_layouts {
            let mut resource_ranges = Vec::new();
            let mut sampler_ranges = Vec::new();
            for entry in layout.entries() {
                match entry.ty {
                    BindingType::Sampler => sampler_ranges.push(range(
                        D3D12_DESCRIPTOR_RANGE_TYPE_SAMPLER,
                        entry.binding,
                        sampler_ranges.len() as u32,
                    )),
                    BindingType::SampledTexture => resource_ranges.push(range(
                        D3D12_DESCRIPTOR_RANGE_TYPE_SRV,
                        entry.binding,
                        resource_ranges.len() as u32,
                    )),
                    BindingType::UniformBuffer => resource_ranges.push(range(
                        D3D12_DESCRIPTOR_RANGE_TYPE_CBV,
                        entry.binding,
                        resource_ranges.len() as u32,
                    )),
                }
            }
            let mut params = SetParams {
                resources: None,
                samplers: None,
            };
            if !resource_ranges.is_empty() {
                params.resources = Some(tables.len() as u32);
                tables.push(resource_ranges);
            }
            if !sampler_ranges.is_empty() {
                params.samplers = Some(tables.len() as u32);
                tables.push(sampler_ranges);
            }
            sets.push(params);
        }
        let root_params: Vec<D3D12_ROOT_PARAMETER> = tables
            .iter()
            .map(|ranges| D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE {
                        NumDescriptorRanges: ranges.len() as u32,
                        pDescriptorRanges: ranges.as_ptr(),
                    },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            })
            .collect();
        let root_desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: root_params.len() as u32,
            pParameters: root_params.as_ptr(),
            NumStaticSamplers: 0,
            pStaticSamplers: std::ptr::null(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT,
        };
        let mut blob: Option<ID3DBlob> = None;
        // SAFETY: `root_desc` and the tables it points at are alive for the call.
        unsafe {
            D3D12SerializeRootSignature(&root_desc, D3D_ROOT_SIGNATURE_VERSION_1_0, &mut blob, None)
        }
        .map_err(hr("D3D12SerializeRootSignature"))?;
        let blob = blob.ok_or(GpuError::Unsupported(
            "root signature serialisation gave no blob",
        ))?;
        // SAFETY: the blob is alive; its pointer and size describe its bytes.
        let bytes = unsafe {
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())
        };
        // SAFETY: the bytes are a serialised root signature.
        let root: ID3D12RootSignature = unsafe { self.device.CreateRootSignature(0, bytes) }
            .map_err(hr("CreateRootSignature"))?;
        drop(tables);

        let inputs: Vec<D3D12_INPUT_ELEMENT_DESC> = desc
            .vertex_input
            .attributes
            .iter()
            .map(|a| D3D12_INPUT_ELEMENT_DESC {
                // Semantics are TEXCOORD<location>, matching the HLSL in shaders/src.
                SemanticName: PCSTR(c"TEXCOORD".as_ptr().cast()),
                SemanticIndex: a.location,
                Format: dxgi_vertex_format(a.format),
                InputSlot: a.binding,
                AlignedByteOffset: a.offset,
                InputSlotClass: D3D12_INPUT_CLASSIFICATION_PER_VERTEX_DATA,
                InstanceDataStepRate: 0,
            })
            .collect();
        let strides = desc
            .vertex_input
            .bindings
            .iter()
            .map(|b| (b.binding, b.stride))
            .collect();

        // The write mask bits are the D3D12 write-enable values: red 1, green 2, blue 4, alpha 8.
        let mut rt_blend = D3D12_RENDER_TARGET_BLEND_DESC {
            RenderTargetWriteMask: desc.color_blend.write_mask.bits,
            ..Default::default()
        };
        match desc.color_blend.blend {
            BlendState::Disabled => {}
            BlendState::SourceOver => {
                rt_blend.BlendEnable = true.into();
                rt_blend.SrcBlend = D3D12_BLEND_SRC_ALPHA;
                rt_blend.DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
                rt_blend.BlendOp = D3D12_BLEND_OP_ADD;
                rt_blend.SrcBlendAlpha = D3D12_BLEND_ONE;
                rt_blend.DestBlendAlpha = D3D12_BLEND_INV_SRC_ALPHA;
                rt_blend.BlendOpAlpha = D3D12_BLEND_OP_ADD;
            }
            BlendState::Premultiplied => {
                rt_blend.BlendEnable = true.into();
                rt_blend.SrcBlend = D3D12_BLEND_ONE;
                rt_blend.DestBlend = D3D12_BLEND_INV_SRC_ALPHA;
                rt_blend.BlendOp = D3D12_BLEND_OP_ADD;
                rt_blend.SrcBlendAlpha = D3D12_BLEND_ONE;
                rt_blend.DestBlendAlpha = D3D12_BLEND_INV_SRC_ALPHA;
                rt_blend.BlendOpAlpha = D3D12_BLEND_OP_ADD;
            }
        }
        let mut blend = D3D12_BLEND_DESC::default();
        blend.RenderTarget[0] = rt_blend;

        let mut pso_desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
            pRootSignature: ManuallyDrop::new(Some(root.clone())),
            VS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: desc.vertex_shader.dxil.as_ptr().cast(),
                BytecodeLength: desc.vertex_shader.dxil.len(),
            },
            PS: D3D12_SHADER_BYTECODE {
                pShaderBytecode: desc.fragment_shader.dxil.as_ptr().cast(),
                BytecodeLength: desc.fragment_shader.dxil.len(),
            },
            BlendState: blend,
            SampleMask: u32::MAX,
            RasterizerState: D3D12_RASTERIZER_DESC {
                FillMode: D3D12_FILL_MODE_SOLID,
                CullMode: match desc.rasterization.cull_mode {
                    CullMode::None => D3D12_CULL_MODE_NONE,
                    CullMode::Front => D3D12_CULL_MODE_FRONT,
                    CullMode::Back => D3D12_CULL_MODE_BACK,
                },
                FrontCounterClockwise: (desc.rasterization.front_face == FrontFace::Ccw).into(),
                DepthClipEnable: true.into(),
                ..Default::default()
            },
            DepthStencilState: depth_stencil_desc(desc.depth_stencil),
            InputLayout: D3D12_INPUT_LAYOUT_DESC {
                pInputElementDescs: inputs.as_ptr(),
                NumElements: inputs.len() as u32,
            },
            PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
            NumRenderTargets: if format == DXGI_FORMAT_UNKNOWN { 0 } else { 1 },
            DSVFormat: if has_depth {
                DXGI_FORMAT_D32_FLOAT
            } else {
                DXGI_FORMAT_UNKNOWN
            },
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            ..Default::default()
        };
        if format != DXGI_FORMAT_UNKNOWN {
            pso_desc.RTVFormats[0] = format;
        }
        // SAFETY: the description and the input elements are alive for the call.
        let pso: Result<ID3D12PipelineState, _> =
            unsafe { self.device.CreateGraphicsPipelineState(&pso_desc) };
        // Release the reference the description took on the root signature.
        drop(unsafe { ManuallyDrop::take(&mut pso_desc.pRootSignature) });
        let pso = pso.map_err(hr("CreateGraphicsPipelineState"))?;

        let vp = desc.viewport;
        let sc = desc.scissor;
        let entry = PipelineEntry {
            pso,
            root,
            viewport: D3D12_VIEWPORT {
                TopLeftX: vp.x,
                TopLeftY: vp.y,
                Width: vp.width,
                Height: vp.height,
                MinDepth: vp.min_depth,
                MaxDepth: vp.max_depth,
            },
            scissor: windows::Win32::Foundation::RECT {
                left: sc.x,
                top: sc.y,
                right: sc.x + sc.width as i32,
                bottom: sc.y + sc.height as i32,
            },
            strides,
            sets,
        };
        self.registry
            .borrow_mut()
            .pipelines
            .insert(pipeline.id(), entry);
        Ok(())
    }

    /// Registers a bind group against its layout: writes its descriptors into
    /// shader-visible heaps, in layout order.
    ///
    /// # Errors
    /// Fails if a resource is unregistered, a uniform range is not 256-byte
    /// aligned, a texture view is a sub-range, or a heap is full.
    pub fn register_bind_group(
        &self,
        group: &BindGroup<'_>,
        layout: &BindGroupLayout,
    ) -> Result<(), GpuError> {
        if self.registry.borrow().bind_groups.contains_key(&group.id()) {
            return Ok(());
        }
        let resources = group.resources();
        let find = |binding: u32| {
            resources
                .iter()
                .find(|(b, _)| *b == binding)
                .map(|(_, r)| r)
                .ok_or(GpuError::Binding("bind group is missing a resource"))
        };
        let non_sampler = layout
            .entries()
            .iter()
            .filter(|e| e.ty != BindingType::Sampler)
            .count() as u32;
        let sampler_count = layout.entries().len() as u32 - non_sampler;
        let srv_base = if non_sampler > 0 {
            Some(alloc_descriptors(
                &self.srv_cursor,
                SRV_DESCRIPTORS,
                non_sampler,
            )?)
        } else {
            None
        };
        let sampler_base = if sampler_count > 0 {
            Some(alloc_descriptors(
                &self.sampler_cursor,
                SAMPLER_DESCRIPTORS,
                sampler_count,
            )?)
        } else {
            None
        };

        let reg = self.registry.borrow();
        let (mut srv_slot, mut sampler_slot) = (0u32, 0u32);
        for entry in layout.entries() {
            let resource = find(entry.binding)?;
            match (entry.ty, resource) {
                (BindingType::UniformBuffer, BindingResource::UniformBuffer(allocation)) => {
                    check_uniform(allocation)?;
                    if !reg
                        .buffers
                        .contains(&(allocation.offset(), allocation.size()))
                    {
                        return Err(GpuError::NotRegistered {
                            kind: "uniform buffer",
                        });
                    }
                    let view = D3D12_CONSTANT_BUFFER_VIEW_DESC {
                        BufferLocation: self.memory.gpu_base + allocation.offset(),
                        SizeInBytes: allocation.size() as u32,
                    };
                    let slot = srv_base.unwrap_or(0) + srv_slot;
                    // SAFETY: the view describes memory in the live memory block.
                    unsafe {
                        self.device.CreateConstantBufferView(
                            Some(&view),
                            cpu_handle(&self.srv_heap, slot, self.srv_increment),
                        )
                    };
                    srv_slot += 1;
                }
                (BindingType::SampledTexture, BindingResource::SampledTexture(view)) => {
                    let texture = view.texture();
                    let key = (texture.allocation().offset(), texture.allocation().size());
                    let tex = reg
                        .textures
                        .get(&key)
                        .ok_or(GpuError::NotRegistered { kind: "texture" })?;
                    if view.range() != full_range(&tex.desc) {
                        return Err(GpuError::Unsupported("image views of a sub-range"));
                    }
                    let slot = srv_base.unwrap_or(0) + srv_slot;
                    let srv = srv_desc(tex.desc.format);
                    // SAFETY: the texture resource is alive and registered; `srv` is
                    // complete for typeless depth resources and `None` otherwise.
                    unsafe {
                        self.device.CreateShaderResourceView(
                            &tex.resource,
                            srv.as_ref()
                                .map(|d| d as *const D3D12_SHADER_RESOURCE_VIEW_DESC),
                            cpu_handle(&self.srv_heap, slot, self.srv_increment),
                        )
                    };
                    srv_slot += 1;
                }
                (BindingType::Sampler, BindingResource::Sampler(_)) => {
                    let slot = sampler_base.unwrap_or(0) + sampler_slot;
                    let sampler = D3D12_SAMPLER_DESC {
                        Filter: D3D12_FILTER_MIN_MAG_MIP_LINEAR,
                        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                        AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
                        MipLODBias: 0.0,
                        MaxAnisotropy: 1,
                        ComparisonFunc: D3D12_COMPARISON_FUNC_NEVER,
                        BorderColor: [0.0; 4],
                        MinLOD: 0.0,
                        MaxLOD: 0.0,
                    };
                    // SAFETY: the description is complete.
                    unsafe {
                        self.device.CreateSampler(
                            &sampler,
                            cpu_handle(&self.sampler_heap, slot, self.sampler_increment),
                        )
                    };
                    sampler_slot += 1;
                }
                _ => return Err(GpuError::Binding("resource does not match its layout")),
            }
        }
        drop(reg);

        let entry = BindGroupEntry {
            resources: srv_base.map(|b| gpu_handle(&self.srv_heap, b, self.srv_increment)),
            samplers: sampler_base
                .map(|b| gpu_handle(&self.sampler_heap, b, self.sampler_increment)),
        };
        self.registry
            .borrow_mut()
            .bind_groups
            .insert(group.id(), entry);
        Ok(())
    }
}

/// Depth state for a pipeline. Without depth state, depth testing and writes are off.
fn depth_stencil_desc(state: Option<DepthStencilState>) -> D3D12_DEPTH_STENCIL_DESC {
    let Some(ds) = state else {
        return D3D12_DEPTH_STENCIL_DESC {
            DepthEnable: false.into(),
            DepthWriteMask: D3D12_DEPTH_WRITE_MASK_ZERO,
            DepthFunc: D3D12_COMPARISON_FUNC_ALWAYS,
            ..Default::default()
        };
    };
    let func = match ds.depth_compare {
        CompareOp::Never => D3D12_COMPARISON_FUNC_NEVER,
        CompareOp::Less => D3D12_COMPARISON_FUNC_LESS,
        CompareOp::LessEqual => D3D12_COMPARISON_FUNC_LESS_EQUAL,
        CompareOp::Equal => D3D12_COMPARISON_FUNC_EQUAL,
        CompareOp::NotEqual => D3D12_COMPARISON_FUNC_NOT_EQUAL,
        CompareOp::GreaterEqual => D3D12_COMPARISON_FUNC_GREATER_EQUAL,
        CompareOp::Greater => D3D12_COMPARISON_FUNC_GREATER,
        CompareOp::Always => D3D12_COMPARISON_FUNC_ALWAYS,
    };
    D3D12_DEPTH_STENCIL_DESC {
        DepthEnable: ds.depth_test.into(),
        DepthWriteMask: if ds.depth_write {
            D3D12_DEPTH_WRITE_MASK_ALL
        } else {
            D3D12_DEPTH_WRITE_MASK_ZERO
        },
        DepthFunc: func,
        StencilEnable: false.into(),
        ..Default::default()
    }
}

fn range(ty: D3D12_DESCRIPTOR_RANGE_TYPE, register: u32, offset: u32) -> D3D12_DESCRIPTOR_RANGE {
    D3D12_DESCRIPTOR_RANGE {
        RangeType: ty,
        NumDescriptors: 1,
        BaseShaderRegister: register,
        RegisterSpace: 0,
        OffsetInDescriptorsFromTableStart: offset,
    }
}

fn check_uniform(allocation: &Allocation) -> Result<(), GpuError> {
    if allocation.offset() % UNIFORM_ALIGNMENT != 0 || allocation.size() % UNIFORM_ALIGNMENT != 0 {
        return Err(GpuError::Binding(
            "uniform buffers must be 256-byte aligned and sized",
        ));
    }
    Ok(())
}

fn buffer_desc(size: u64) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    }
}

fn full_range(desc: &TextureDesc) -> SubresourceRange {
    SubresourceRange {
        base_mip: 0,
        mip_count: desc.mip_levels,
        base_layer: 0,
        layer_count: desc.array_layers,
    }
}

impl Drop for Dx12Device {
    fn drop(&mut self) {
        let _ = self.wait_idle();
        // SAFETY: the event was created in `new` and is closed exactly once.
        let _ = unsafe { CloseHandle(self.fence_event) };
    }
}
