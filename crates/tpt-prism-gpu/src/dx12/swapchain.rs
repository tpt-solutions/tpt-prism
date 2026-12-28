// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! DX12 swapchain: a flip-model DXGI swapchain, back-buffer render target views,
//! fence-paced frames and command recording.

use std::ffi::c_void;
use std::rc::Rc;

use tpt_prism_command::{Command, CommandBuffer, ImageUsage, IndexType};
use tpt_prism_contracts::ensures;
use tpt_prism_surface::{PresentMode, SurfaceError, SwapchainBackend, SwapchainDesc};
use windows::core::Interface;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_UNSPECIFIED, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_D32_FLOAT,
    DXGI_FORMAT_R16_UINT, DXGI_FORMAT_R32_UINT, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGISwapChain1, IDXGISwapChain3, DXGI_PRESENT, DXGI_SCALING_STRETCH, DXGI_SWAP_CHAIN_DESC1,
    DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};

use super::device::{cpu_handle, hr, release_barrier, transition, Dx12Device, PipelineEntry};
use crate::GpuError;

/// Back buffers. Flip-model swapchains need at least two.
const BUFFER_COUNT: u32 = 3;

/// A swapchain for the device's window. Implements [`SwapchainBackend`].
pub struct Dx12Swapchain {
    device: Rc<Dx12Device>,
    swapchain: IDXGISwapChain3,
    rtv_heap: ID3D12DescriptorHeap,
    rtv_increment: u32,
    buffers: Vec<ID3D12Resource>,
    /// Depth buffer sized to the back buffers, in `DEPTH_WRITE` state.
    depth: ID3D12Resource,
    /// Heap holding the single depth-stencil view of `depth`.
    dsv_heap: ID3D12DescriptorHeap,
    format: DXGI_FORMAT,
    sync_interval: u32,
    allocator: ID3D12CommandAllocator,
    list: ID3D12GraphicsCommandList,
    /// Fence value the last submission signals; waited on before reuse.
    last_submitted: u64,
}

/// Creates the depth buffer and writes its depth-stencil view into `dsv_heap` slot 0.
fn create_depth(
    device: &Dx12Device,
    dsv_heap: &ID3D12DescriptorHeap,
    width: u32,
    height: u32,
) -> Result<ID3D12Resource, GpuError> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: width as u64,
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_D32_FLOAT,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_UNKNOWN,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES {
        Type: D3D12_HEAP_TYPE_DEFAULT,
        ..Default::default()
    };
    let clear = D3D12_CLEAR_VALUE {
        Format: DXGI_FORMAT_D32_FLOAT,
        Anonymous: D3D12_CLEAR_VALUE_0 {
            DepthStencil: D3D12_DEPTH_STENCIL_VALUE {
                Depth: 1.0,
                Stencil: 0,
            },
        },
    };
    let mut resource: Option<ID3D12Resource> = None;
    // SAFETY: the descriptions are complete; the out pointer is valid.
    unsafe {
        device.device.CreateCommittedResource(
            &heap,
            D3D12_HEAP_FLAG_NONE,
            &desc,
            D3D12_RESOURCE_STATE_DEPTH_WRITE,
            Some(&clear),
            &mut resource,
        )
    }
    .map_err(hr("CreateCommittedResource (depth buffer)"))?;
    let resource = resource.ok_or(GpuError::Unsupported("driver returned no depth buffer"))?;
    // SAFETY: the resource and heap are alive; the view goes in slot 0 of a one-slot heap.
    unsafe {
        device
            .device
            .CreateDepthStencilView(&resource, None, cpu_handle(dsv_heap, 0, 0))
    };
    Ok(resource)
}

fn sync_interval(mode: PresentMode) -> u32 {
    match mode {
        // DX12 has no mailbox present; a vsync interval of 1 is the closest.
        PresentMode::VSync | PresentMode::Mailbox => 1,
        PresentMode::Immediate => 0,
    }
}

fn backend_error(what: &'static str) -> impl Fn(GpuError) -> SurfaceError {
    move |_| SurfaceError::Backend(what)
}

fn windows_error(what: &'static str) -> impl Fn(windows::core::Error) -> SurfaceError {
    move |_| SurfaceError::Backend(what)
}

/// Fetches the back buffers and creates one render target view per buffer.
fn create_targets(
    swapchain: &IDXGISwapChain3,
    device: &Dx12Device,
    rtv_heap: &ID3D12DescriptorHeap,
    increment: u32,
) -> Result<Vec<ID3D12Resource>, GpuError> {
    let mut buffers = Vec::with_capacity(BUFFER_COUNT as usize);
    for index in 0..BUFFER_COUNT {
        // SAFETY: the index is within the buffer count the swapchain was created with.
        let buffer: ID3D12Resource =
            unsafe { swapchain.GetBuffer(index) }.map_err(hr("IDXGISwapChain::GetBuffer"))?;
        // SAFETY: the buffer and heap are alive; the view is created in its own slot.
        unsafe {
            device.device.CreateRenderTargetView(
                &buffer,
                None,
                cpu_handle(rtv_heap, index, increment),
            )
        };
        buffers.push(buffer);
    }
    Ok(buffers)
}

impl Dx12Swapchain {
    /// Creates a flip-model swapchain on the device's window.
    ///
    /// # Errors
    /// Fails if DXGI or D3D12 rejects the swapchain or its resources.
    pub fn new(device: Rc<Dx12Device>, desc: SwapchainDesc) -> Result<Self, GpuError> {
        let format = DXGI_FORMAT_B8G8R8A8_UNORM;
        let swap_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: desc.width,
            Height: desc.height,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: BUFFER_COUNT,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_UNSPECIFIED,
            ..Default::default()
        };
        // SAFETY: the queue is alive; the window handle is the one the device was made for.
        let swapchain1: IDXGISwapChain1 = unsafe {
            device.factory.CreateSwapChainForHwnd(
                &device.queue,
                HWND(device.hwnd as *mut c_void),
                &swap_desc,
                None,
                None,
            )
        }
        .map_err(hr("IDXGIFactory2::CreateSwapChainForHwnd"))?;
        let swapchain: IDXGISwapChain3 = swapchain1
            .cast()
            .map_err(hr("IDXGISwapChain1::cast to IDXGISwapChain3"))?;

        let rtv_desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            NumDescriptors: BUFFER_COUNT,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
            NodeMask: 0,
        };
        // SAFETY: the description is complete.
        let rtv_heap: ID3D12DescriptorHeap =
            unsafe { device.device.CreateDescriptorHeap(&rtv_desc) }
                .map_err(hr("CreateDescriptorHeap (RTV)"))?;
        // SAFETY: plain query.
        let rtv_increment = unsafe {
            device
                .device
                .GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV)
        };
        let buffers = create_targets(&swapchain, &device, &rtv_heap, rtv_increment)?;

        let dsv_desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_DSV,
            NumDescriptors: 1,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_NONE,
            NodeMask: 0,
        };
        // SAFETY: the description is complete.
        let dsv_heap: ID3D12DescriptorHeap =
            unsafe { device.device.CreateDescriptorHeap(&dsv_desc) }
                .map_err(hr("CreateDescriptorHeap (DSV)"))?;
        let depth = create_depth(&device, &dsv_heap, desc.width, desc.height)?;

        // SAFETY: the device is alive; allocator and list are created on it.
        let allocator: ID3D12CommandAllocator = unsafe {
            device
                .device
                .CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT)
        }
        .map_err(hr("CreateCommandAllocator"))?;
        let list: ID3D12GraphicsCommandList = unsafe {
            device.device.CreateCommandList(
                0,
                D3D12_COMMAND_LIST_TYPE_DIRECT,
                &allocator,
                None::<&ID3D12PipelineState>,
            )
        }
        .map_err(hr("CreateCommandList"))?;
        // A freshly created list is open; close it so the first submit can reset it.
        // SAFETY: the list is open and not executing.
        unsafe { list.Close() }.map_err(hr("ID3D12GraphicsCommandList::Close"))?;

        Ok(Self {
            device,
            swapchain,
            rtv_heap,
            rtv_increment,
            buffers,
            depth,
            dsv_heap,
            format,
            sync_interval: sync_interval(desc.present_mode),
            allocator,
            list,
            last_submitted: 0,
        })
    }

    /// Translates recorded commands into the native command list for back buffer `index`.
    fn record(&self, index: u32, commands: &CommandBuffer) -> Result<(), GpuError> {
        let d = &*self.device;
        let list = &self.list;
        let reg = d.registry.borrow();
        let backbuffer = self
            .buffers
            .get(index as usize)
            .ok_or(GpuError::Binding("back buffer index out of range"))?;
        let rtv = cpu_handle(&self.rtv_heap, index, self.rtv_increment);
        let heaps = [Some(d.srv_heap.clone()), Some(d.sampler_heap.clone())];
        // SAFETY: the list is recording; the heaps are shader-visible and alive.
        unsafe { list.SetDescriptorHeaps(&heaps) };

        let mut pipeline: Option<&PipelineEntry> = None;
        let mut offscreen_open = false;
        for command in commands.commands() {
            match *command {
                Command::BeginRenderPass {
                    render_pass,
                    framebuffer,
                } => {
                    // An offscreen framebuffer (registered from a depth view) is a
                    // depth-only pass; anything else targets this frame's back buffer.
                    if let Some(off) = reg.framebuffers.get(&framebuffer) {
                        let pass =
                            reg.render_passes
                                .get(&render_pass)
                                .ok_or(GpuError::NotRegistered {
                                    kind: "render pass",
                                })?;
                        let target = reg
                            .textures
                            .get(&off.target)
                            .ok_or(GpuError::NotRegistered { kind: "texture" })?;
                        if target.state.get() != D3D12_RESOURCE_STATE_DEPTH_WRITE {
                            return Err(GpuError::Binding(
                                "offscreen target must be in DEPTH_WRITE (transition it first)",
                            ));
                        }
                        // SAFETY: the list is recording; the view is alive in the DSV heap.
                        unsafe {
                            list.OMSetRenderTargets(0, None, false, Some(&off.dsv));
                            list.ClearDepthStencilView(
                                off.dsv,
                                D3D12_CLEAR_FLAG_DEPTH,
                                pass.clear_depth,
                                0,
                                None,
                            );
                        }
                        offscreen_open = true;
                        continue;
                    }
                    let entry =
                        reg.render_passes
                            .get(&render_pass)
                            .ok_or(GpuError::NotRegistered {
                                kind: "render pass",
                            })?;
                    if entry.color_count != 1 || entry.format != self.format {
                        return Err(GpuError::Unsupported(
                            "swapchain passes need one BGRA8 colour attachment",
                        ));
                    }
                    let barrier = transition(
                        backbuffer,
                        D3D12_RESOURCE_STATE_PRESENT,
                        D3D12_RESOURCE_STATE_RENDER_TARGET,
                    );
                    let dsv = cpu_handle(&self.dsv_heap, 0, 0);
                    // SAFETY: the list is recording; the barrier is released after the call.
                    // The depth buffer stays in DEPTH_WRITE, so it needs no barrier.
                    unsafe {
                        list.ResourceBarrier(std::slice::from_ref(&barrier));
                        if entry.has_depth {
                            list.OMSetRenderTargets(1, Some(&rtv), false, Some(&dsv));
                            list.ClearDepthStencilView(
                                dsv,
                                D3D12_CLEAR_FLAG_DEPTH,
                                entry.clear_depth,
                                0,
                                None,
                            );
                        } else {
                            list.OMSetRenderTargets(1, Some(&rtv), false, None);
                        }
                        list.ClearRenderTargetView(rtv, &entry.clear, None);
                    }
                    release_barrier(barrier);
                }
                Command::EndRenderPass => {
                    if offscreen_open {
                        // An offscreen pass leaves its target in DEPTH_WRITE; no barrier.
                        offscreen_open = false;
                        continue;
                    }
                    let barrier = transition(
                        backbuffer,
                        D3D12_RESOURCE_STATE_RENDER_TARGET,
                        D3D12_RESOURCE_STATE_PRESENT,
                    );
                    // SAFETY: as above.
                    unsafe { list.ResourceBarrier(std::slice::from_ref(&barrier)) };
                    release_barrier(barrier);
                }
                Command::TransitionTexture { allocation, usage } => {
                    let key = (allocation.offset(), allocation.size());
                    let tex = reg
                        .textures
                        .get(&key)
                        .ok_or(GpuError::NotRegistered { kind: "texture" })?;
                    let target = match usage {
                        ImageUsage::DepthTarget => D3D12_RESOURCE_STATE_DEPTH_WRITE,
                        ImageUsage::ShaderRead => D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
                        ImageUsage::ColorTarget => D3D12_RESOURCE_STATE_RENDER_TARGET,
                    };
                    let before = tex.state.get();
                    if before != target {
                        let barrier = transition(&tex.resource, before, target);
                        // SAFETY: the list is recording; the barrier is released below.
                        unsafe { list.ResourceBarrier(std::slice::from_ref(&barrier)) };
                        release_barrier(barrier);
                        tex.state.set(target);
                    }
                }
                Command::BeginComputePass | Command::EndComputePass => {
                    return Err(GpuError::Unsupported("compute passes on DX12"));
                }
                Command::BindPipeline { pipeline: id } => {
                    let entry = reg
                        .pipelines
                        .get(&id)
                        .ok_or(GpuError::NotRegistered { kind: "pipeline" })?;
                    // SAFETY: the pipeline state and root signature are alive in the registry.
                    unsafe {
                        list.SetPipelineState(&entry.pso);
                        list.SetGraphicsRootSignature(&entry.root);
                        list.RSSetViewports(std::slice::from_ref(&entry.viewport));
                        list.RSSetScissorRects(std::slice::from_ref(&entry.scissor));
                        list.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                    }
                    pipeline = Some(entry);
                }
                Command::BindVertexBuffer { slot, allocation } => {
                    let current = pipeline.ok_or(GpuError::Binding("no pipeline bound"))?;
                    let stride = current
                        .strides
                        .iter()
                        .find(|(s, _)| *s == slot)
                        .map(|(_, stride)| *stride)
                        .ok_or(GpuError::Binding(
                            "vertex slot has no binding in the pipeline",
                        ))?;
                    if !reg
                        .buffers
                        .contains(&(allocation.offset(), allocation.size()))
                    {
                        return Err(GpuError::NotRegistered {
                            kind: "vertex buffer",
                        });
                    }
                    let view = D3D12_VERTEX_BUFFER_VIEW {
                        BufferLocation: d.memory.gpu_base + allocation.offset(),
                        SizeInBytes: allocation.size() as u32,
                        StrideInBytes: stride,
                    };
                    // SAFETY: the view points into the live memory block.
                    unsafe { list.IASetVertexBuffers(slot, Some(std::slice::from_ref(&view))) };
                }
                Command::BindIndexBuffer {
                    allocation,
                    index_type,
                } => {
                    if !reg
                        .buffers
                        .contains(&(allocation.offset(), allocation.size()))
                    {
                        return Err(GpuError::NotRegistered {
                            kind: "index buffer",
                        });
                    }
                    let format = match index_type {
                        IndexType::U16 => DXGI_FORMAT_R16_UINT,
                        IndexType::U32 => DXGI_FORMAT_R32_UINT,
                    };
                    let view = D3D12_INDEX_BUFFER_VIEW {
                        BufferLocation: d.memory.gpu_base + allocation.offset(),
                        SizeInBytes: allocation.size() as u32,
                        Format: format,
                    };
                    // SAFETY: as for the vertex buffer.
                    unsafe { list.IASetIndexBuffer(Some(&view)) };
                }
                Command::BindGroup { set, group } => {
                    let current = pipeline.ok_or(GpuError::Binding("no pipeline bound"))?;
                    let params = current
                        .sets
                        .get(set as usize)
                        .ok_or(GpuError::Binding("set index outside the pipeline layout"))?;
                    let bound = reg
                        .bind_groups
                        .get(&group)
                        .ok_or(GpuError::NotRegistered { kind: "bind group" })?;
                    if params.resources.is_some() != bound.resources.is_some()
                        || params.samplers.is_some() != bound.samplers.is_some()
                    {
                        return Err(GpuError::Binding(
                            "bind group does not match the pipeline layout",
                        ));
                    }
                    // SAFETY: the root parameters and descriptor blocks were created with the pipeline.
                    unsafe {
                        if let (Some(root), Some(handle)) = (params.resources, bound.resources) {
                            list.SetGraphicsRootDescriptorTable(root, handle);
                        }
                        if let (Some(root), Some(handle)) = (params.samplers, bound.samplers) {
                            list.SetGraphicsRootDescriptorTable(root, handle);
                        }
                    }
                }
                Command::SetStencilReference { .. } => {
                    return Err(GpuError::Unsupported("stencil reference on DX12"));
                }
                Command::CopyTexture { .. } => {
                    return Err(GpuError::Unsupported("texture copy on DX12"));
                }
                Command::Draw {
                    first_vertex,
                    vertices,
                    instances,
                } => {
                    // SAFETY: recording.
                    unsafe { list.DrawInstanced(vertices, instances, first_vertex, 0) };
                }
                Command::DrawIndexed { indices, instances } => {
                    // SAFETY: recording.
                    unsafe { list.DrawIndexedInstanced(indices, instances, 0, 0, 0) };
                }
            }
        }
        Ok(())
    }
}

impl SwapchainBackend for Dx12Swapchain {
    fn image_count(&self) -> u32 {
        BUFFER_COUNT
    }

    fn acquire_next_image(&mut self) -> Result<u32, SurfaceError> {
        self.device
            .wait_for(self.last_submitted)
            .map_err(backend_error("waiting for the previous frame"))?;
        // SAFETY: plain query on a live swapchain.
        let index = unsafe { self.swapchain.GetCurrentBackBufferIndex() };
        ensures!(
            index < self.image_count(),
            "acquired back buffer index must be inside the swapchain"
        );
        Ok(index)
    }

    fn submit(&mut self, index: u32, commands: &CommandBuffer) -> Result<(), SurfaceError> {
        // SAFETY: the previous frame finished (waited in `acquire_next_image`), so the
        // allocator and list are idle.
        unsafe {
            self.allocator
                .Reset()
                .map_err(windows_error("ID3D12CommandAllocator::Reset"))?;
            self.list
                .Reset(&self.allocator, None::<&ID3D12PipelineState>)
                .map_err(windows_error("ID3D12GraphicsCommandList::Reset"))?;
        }
        if let Err(e) = self.record(index, commands) {
            // SAFETY: the list is open; close it so the next submit can reset it.
            let _ = unsafe { self.list.Close() };
            return Err(match e {
                GpuError::Unsupported(what) => SurfaceError::Backend(what),
                _ => SurfaceError::Backend("command recording failed"),
            });
        }
        // SAFETY: recording is finished.
        unsafe { self.list.Close() }.map_err(windows_error("ID3D12GraphicsCommandList::Close"))?;
        let lists = [Some(
            self.list
                .cast::<ID3D12CommandList>()
                .map_err(windows_error("cast command list"))?,
        )];
        // SAFETY: the list is closed; its allocator stays alive until the fence wait.
        unsafe { self.device.queue.ExecuteCommandLists(&lists) };
        self.last_submitted = self
            .device
            .signal()
            .map_err(backend_error("signalling the queue"))?;
        Ok(())
    }

    fn present(&mut self, _index: u32) -> Result<(), SurfaceError> {
        // SAFETY: the swapchain is alive; the flags are zero.
        unsafe { self.swapchain.Present(self.sync_interval, DXGI_PRESENT(0)) }
            .ok()
            .map_err(windows_error("IDXGISwapChain::Present"))
    }

    fn recreate(&mut self, desc: &SwapchainDesc) -> Result<(), SurfaceError> {
        self.device
            .wait_idle()
            .map_err(backend_error("waiting for the GPU before resize"))?;
        // Back buffers must be released before the swapchain can resize.
        self.buffers.clear();
        // SAFETY: no outstanding references to the back buffers remain.
        unsafe {
            self.swapchain.ResizeBuffers(
                BUFFER_COUNT,
                desc.width,
                desc.height,
                self.format,
                DXGI_SWAP_CHAIN_FLAG(0),
            )
        }
        .map_err(windows_error("IDXGISwapChain::ResizeBuffers"))?;
        self.buffers = create_targets(
            &self.swapchain,
            &self.device,
            &self.rtv_heap,
            self.rtv_increment,
        )
        .map_err(backend_error("creating back buffer views"))?;
        self.depth = create_depth(&self.device, &self.dsv_heap, desc.width, desc.height)
            .map_err(backend_error("creating the depth buffer"))?;
        self.sync_interval = sync_interval(desc.present_mode);
        Ok(())
    }
}

impl Drop for Dx12Swapchain {
    fn drop(&mut self) {
        let _ = self.device.wait_idle();
    }
}
