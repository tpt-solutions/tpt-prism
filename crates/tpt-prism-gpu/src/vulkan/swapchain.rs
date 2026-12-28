// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Vulkan swapchain: image views, synchronisation, command execution and presentation.

use std::collections::HashMap;
use std::rc::Rc;

use ash::vk;
use tpt_prism_command::{Command, CommandBuffer, IndexType};
use tpt_prism_contracts::ensures;
use tpt_prism_surface::{PresentMode, SurfaceError, SwapchainBackend, SwapchainDesc};

use super::device::{native, Device};
use crate::GpuError;

/// A swapchain for the device's window. Implements [`SwapchainBackend`].
pub struct VulkanSwapchain {
    device: Rc<Device>,
    chain: Chain,
    /// Framebuffers keyed by `(render pass id, image index)`, created on first use.
    framebuffers: HashMap<(u64, u32), vk::Framebuffer>,
    command_buffer: vk::CommandBuffer,
    image_available: vk::Semaphore,
    /// One semaphore per swapchain image. Presentation keeps the semaphore it waited
    /// on until that image is acquired again, so a single shared semaphore can be
    /// signalled while presentation still holds it.
    render_finished: Vec<vk::Semaphore>,
    in_flight: vk::Fence,
}

/// Creates `count` binary semaphores for the per-image `render_finished` list.
///
/// # Errors
/// Fails if a semaphore cannot be created. Any created so far are destroyed.
fn create_render_finished(device: &Device, count: usize) -> Result<Vec<vk::Semaphore>, GpuError> {
    let sem = vk::SemaphoreCreateInfo::default();
    let mut out: Vec<vk::Semaphore> = Vec::with_capacity(count);
    for _ in 0..count {
        // SAFETY: the device is valid and the create info is complete.
        match unsafe { device.device.create_semaphore(&sem, None) } {
            Ok(s) => out.push(s),
            Err(e) => {
                for s in out {
                    // SAFETY: each semaphore was created above and is not in use.
                    unsafe { device.device.destroy_semaphore(s, None) };
                }
                return Err(native("vkCreateSemaphore")(e));
            }
        }
    }
    Ok(out)
}

/// Depth format of the swapchain's depth buffer. Passes with a depth attachment must use it.
const DEPTH_FORMAT: vk::Format = vk::Format::D32_SFLOAT;

/// A depth buffer owned by the swapchain. It has its own device-local memory,
/// because the device's shared block is host-visible.
struct DepthTarget {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

/// The driver objects that depend on the swapchain size and format.
struct Chain {
    swapchain: vk::SwapchainKHR,
    views: Vec<vk::ImageView>,
    depth: Option<DepthTarget>,
    format: vk::Format,
    extent: vk::Extent2D,
    present_mode: vk::PresentModeKHR,
}

fn vk_present_mode(mode: PresentMode) -> vk::PresentModeKHR {
    match mode {
        PresentMode::VSync => vk::PresentModeKHR::FIFO,
        PresentMode::Immediate => vk::PresentModeKHR::IMMEDIATE,
        PresentMode::Mailbox => vk::PresentModeKHR::MAILBOX,
    }
}

fn backend_error(what: &'static str) -> impl Fn(vk::Result) -> SurfaceError {
    move |_| SurfaceError::Backend(what)
}

/// Creates the depth buffer for a swapchain of `extent`.
fn create_depth(device: &Device, extent: vk::Extent2D) -> Result<DepthTarget, GpuError> {
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(DEPTH_FORMAT)
        .extent(vk::Extent3D {
            width: extent.width,
            height: extent.height,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED);
    // SAFETY: the info is complete.
    let image = unsafe { device.device.create_image(&info, None) }
        .map_err(native("vkCreateImage (depth)"))?;
    // SAFETY: `image` is valid.
    let req = unsafe { device.device.get_image_memory_requirements(image) };
    // SAFETY: the physical device belongs to this instance.
    let props = unsafe {
        device
            .instance
            .get_physical_device_memory_properties(device.physical)
    };
    let memory_type = (0..props.memory_type_count)
        .find(|&i| {
            req.memory_type_bits & (1 << i) != 0
                && props.memory_types[i as usize]
                    .property_flags
                    .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
        })
        .ok_or(GpuError::Binding(
            "no device-local memory type for the depth buffer",
        ))?;
    let alloc = vk::MemoryAllocateInfo::default()
        .allocation_size(req.size)
        .memory_type_index(memory_type);
    // SAFETY: the memory type was chosen from this device's properties.
    let memory = unsafe { device.device.allocate_memory(&alloc, None) }
        .map_err(native("vkAllocateMemory (depth)"))?;
    // SAFETY: the memory is fresh and at least `req.size` bytes.
    unsafe { device.device.bind_image_memory(image, memory, 0) }
        .map_err(native("vkBindImageMemory (depth)"))?;
    let view_info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(DEPTH_FORMAT)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::DEPTH,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        });
    // SAFETY: `image` is valid and bound.
    let view = unsafe { device.device.create_image_view(&view_info, None) }
        .map_err(native("vkCreateImageView (depth)"))?;
    Ok(DepthTarget {
        image,
        memory,
        view,
    })
}

/// Destroys a depth buffer. The device must be idle.
fn destroy_depth(device: &Device, depth: DepthTarget) {
    // SAFETY: the caller made the device idle, so nothing references these.
    unsafe {
        device.device.destroy_image_view(depth.view, None);
        device.device.destroy_image(depth.image, None);
        device.device.free_memory(depth.memory, None);
    }
}

/// Creates the swapchain and its image views. `old` is retired by the driver
/// and destroyed here.
fn build_chain(
    device: &Device,
    desc: SwapchainDesc,
    old: vk::SwapchainKHR,
) -> Result<Chain, GpuError> {
    // SAFETY: the physical device and surface belong to this device's instance.
    let caps = unsafe {
        device
            .surface_loader
            .get_physical_device_surface_capabilities(device.physical, device.surface)
    }
    .map_err(native("vkGetPhysicalDeviceSurfaceCapabilitiesKHR"))?;
    let formats = unsafe {
        device
            .surface_loader
            .get_physical_device_surface_formats(device.physical, device.surface)
    }
    .map_err(native("vkGetPhysicalDeviceSurfaceFormatsKHR"))?;
    let modes = unsafe {
        device
            .surface_loader
            .get_physical_device_surface_present_modes(device.physical, device.surface)
    }
    .map_err(native("vkGetPhysicalDeviceSurfacePresentModesKHR"))?;

    let chosen = formats
        .iter()
        .find(|f| {
            f.format == vk::Format::B8G8R8A8_UNORM
                && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR
        })
        .or_else(|| formats.first())
        .copied()
        .ok_or(GpuError::Unsupported("surface without formats"))?;

    let wanted = vk_present_mode(desc.present_mode);
    // FIFO is required by the specification, so it is the fallback.
    let present_mode = if modes.contains(&wanted) {
        wanted
    } else {
        vk::PresentModeKHR::FIFO
    };

    let extent = if caps.current_extent.width != u32::MAX {
        caps.current_extent
    } else {
        vk::Extent2D {
            width: desc
                .width
                .clamp(caps.min_image_extent.width, caps.max_image_extent.width),
            height: desc
                .height
                .clamp(caps.min_image_extent.height, caps.max_image_extent.height),
        }
    };
    let mut image_count = caps.min_image_count + 1;
    if caps.max_image_count > 0 {
        image_count = image_count.min(caps.max_image_count);
    }

    let info = vk::SwapchainCreateInfoKHR::default()
        .surface(device.surface)
        .min_image_count(image_count)
        .image_format(chosen.format)
        .image_color_space(chosen.color_space)
        .image_extent(extent)
        .image_array_layers(1)
        .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
        .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
        .pre_transform(caps.current_transform)
        .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
        .present_mode(present_mode)
        .clipped(true)
        .old_swapchain(old);
    // SAFETY: `info` and the surface are valid for this device.
    let swapchain = unsafe { device.swapchain_loader.create_swapchain(&info, None) }
        .map_err(native("vkCreateSwapchainKHR"))?;
    if old != vk::SwapchainKHR::null() {
        // SAFETY: the old chain is retired; the caller made the device idle.
        unsafe { device.swapchain_loader.destroy_swapchain(old, None) };
    }
    // SAFETY: `swapchain` is valid.
    let images = unsafe { device.swapchain_loader.get_swapchain_images(swapchain) }
        .map_err(native("vkGetSwapchainImagesKHR"))?;
    let mut views = Vec::with_capacity(images.len());
    for &image in &images {
        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(chosen.format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        // SAFETY: `image` belongs to the swapchain just created.
        views.push(
            unsafe { device.device.create_image_view(&view_info, None) }
                .map_err(native("vkCreateImageView"))?,
        );
    }
    let depth = create_depth(device, extent)?;
    Ok(Chain {
        swapchain,
        views,
        depth: Some(depth),
        format: chosen.format,
        extent,
        present_mode,
    })
}

impl VulkanSwapchain {
    /// Creates a swapchain for the device's window, with its synchronisation objects.
    ///
    /// # Errors
    /// Fails if the surface cannot be queried or a native call fails.
    pub fn new(device: Rc<Device>, desc: SwapchainDesc) -> Result<Self, GpuError> {
        let chain = build_chain(&device, desc, vk::SwapchainKHR::null())?;
        let alloc = vk::CommandBufferAllocateInfo::default()
            .command_pool(device.command_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        let sem = vk::SemaphoreCreateInfo::default();
        // Created signalled, so the first acquire does not wait forever.
        let fence = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
        let render_finished = create_render_finished(&device, chain.views.len())?;
        // SAFETY: the device and pool are valid, and every info struct is complete.
        unsafe {
            let command_buffer = device
                .device
                .allocate_command_buffers(&alloc)
                .map_err(native("vkAllocateCommandBuffers"))?[0];
            let image_available = device
                .device
                .create_semaphore(&sem, None)
                .map_err(native("vkCreateSemaphore"))?;
            let in_flight = device
                .device
                .create_fence(&fence, None)
                .map_err(native("vkCreateFence"))?;
            Ok(Self {
                device,
                chain,
                framebuffers: HashMap::new(),
                command_buffer,
                image_available,
                render_finished,
                in_flight,
            })
        }
    }

    /// Swapchain format. Render passes that target the swapchain must use it.
    pub fn format(&self) -> vk::Format {
        self.chain.format
    }

    /// Current extent in pixels.
    pub fn extent(&self) -> vk::Extent2D {
        self.chain.extent
    }

    /// The presentation mode the driver accepted.
    pub fn present_mode(&self) -> vk::PresentModeKHR {
        self.chain.present_mode
    }

    /// Destroys framebuffers and views. The device must be idle.
    fn destroy_views_and_framebuffers(&mut self) {
        // SAFETY: called only after the device is idle, so nothing references these.
        unsafe {
            for (_, fb) in self.framebuffers.drain() {
                self.device.device.destroy_framebuffer(fb, None);
            }
            for view in self.chain.views.drain(..) {
                self.device.device.destroy_image_view(view, None);
            }
            if let Some(depth) = self.chain.depth.take() {
                destroy_depth(&self.device, depth);
            }
        }
    }

    fn framebuffer(
        &mut self,
        render_pass: u64,
        index: u32,
    ) -> Result<vk::Framebuffer, SurfaceError> {
        if let Some(fb) = self.framebuffers.get(&(render_pass, index)) {
            return Ok(*fb);
        }
        let (rp, color_count, depth_format) = {
            let reg = self.device.registry.borrow();
            let entry = reg
                .render_passes
                .get(&render_pass)
                .ok_or(SurfaceError::Backend("render pass not registered"))?;
            (entry.render_pass, entry.color_count, entry.depth_format)
        };
        if color_count != 1 {
            return Err(SurfaceError::Backend(
                "swapchain passes must have exactly one colour attachment",
            ));
        }
        let mut attachments = vec![self.chain.views[index as usize]];
        if let Some(format) = depth_format {
            if format != DEPTH_FORMAT {
                return Err(SurfaceError::Backend(
                    "swapchain depth attachments must be Depth32Float",
                ));
            }
            let depth = self
                .chain
                .depth
                .as_ref()
                .ok_or(SurfaceError::Backend("swapchain has no depth buffer"))?;
            attachments.push(depth.view);
        }
        let info = vk::FramebufferCreateInfo::default()
            .render_pass(rp)
            .attachments(&attachments)
            .width(self.chain.extent.width)
            .height(self.chain.extent.height)
            .layers(1);
        // SAFETY: the render pass and view belong to this device and are alive.
        let fb = unsafe { self.device.device.create_framebuffer(&info, None) }
            .map_err(backend_error("vkCreateFramebuffer"))?;
        self.framebuffers.insert((render_pass, index), fb);
        Ok(fb)
    }

    /// Translates recorded commands into the native command buffer.
    fn record(&mut self, index: u32, commands: &CommandBuffer) -> Result<(), SurfaceError> {
        let d = self.device.clone();
        let cb = self.command_buffer;
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: the command buffer belongs to the pool and is not in flight (the
        // fence was waited on in `acquire_next_image`).
        unsafe {
            d.device
                .reset_command_buffer(cb, vk::CommandBufferResetFlags::empty())
                .map_err(backend_error("vkResetCommandBuffer"))?;
            d.device
                .begin_command_buffer(cb, &begin)
                .map_err(backend_error("vkBeginCommandBuffer"))?;
        }
        let extent = self.chain.extent;
        record_commands(&d, cb, commands, |render_pass| {
            Ok((self.framebuffer(render_pass, index)?, extent))
        })?;
        // SAFETY: recording was begun above.
        unsafe { d.device.end_command_buffer(cb) }.map_err(backend_error("vkEndCommandBuffer"))
    }
}

/// Records `commands` into `cb`, which must be recording. A pass whose framebuffer is not
/// registered draws to the swapchain image: `swapchain_pass` gives that image's framebuffer
/// and extent for the pass's render pass id.
pub(crate) fn record_commands(
    d: &Device,
    cb: vk::CommandBuffer,
    commands: &CommandBuffer,
    mut swapchain_pass: impl FnMut(u64) -> Result<(vk::Framebuffer, vk::Extent2D), SurfaceError>,
) -> Result<(), SurfaceError> {
    let mut pipeline_layout = vk::PipelineLayout::null();
    for command in commands.commands() {
        match *command {
            Command::BeginRenderPass {
                render_pass,
                framebuffer,
            } => {
                // An offscreen framebuffer (registered from views) wins; otherwise the pass
                // targets the swapchain image for this frame.
                let offscreen = d
                    .registry
                    .borrow()
                    .framebuffers
                    .get(&framebuffer)
                    .map(|f| (f.framebuffer, f.extent, f.attachments.clone()));
                let (fb, extent, targets) = match offscreen {
                    Some((fb, (w, h), targets)) => (
                        fb,
                        vk::Extent2D {
                            width: w,
                            height: h,
                        },
                        Some(targets),
                    ),
                    None => {
                        let (fb, extent) = swapchain_pass(render_pass)?;
                        (fb, extent, None)
                    }
                };
                let (rp, clear, color_count, has_depth, clear_depth) = {
                    let reg = d.registry.borrow();
                    let entry = reg
                        .render_passes
                        .get(&render_pass)
                        .ok_or(SurfaceError::Backend("render pass not registered"))?;
                    let rp = if targets.is_some() {
                        entry.offscreen
                    } else {
                        entry.render_pass
                    };
                    (
                        rp,
                        entry.clear,
                        entry.color_count,
                        entry.depth_format.is_some(),
                        entry.clear_depth,
                    )
                };
                if let Some(targets) = targets {
                    // The pass leaves each attachment in the layout its kind needs.
                    let mut reg = d.registry.borrow_mut();
                    for (key, is_depth) in targets {
                        let layout = if is_depth {
                            vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL
                        } else {
                            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
                        };
                        reg.images
                            .get_mut(&key)
                            .ok_or(SurfaceError::Backend("offscreen target not registered"))?
                            .layout = layout;
                    }
                }
                // One clear value per attachment: colour first, then depth.
                let mut clear_values = Vec::with_capacity(2);
                if color_count > 0 {
                    clear_values.push(vk::ClearValue {
                        color: vk::ClearColorValue { float32: clear },
                    });
                }
                if has_depth {
                    clear_values.push(vk::ClearValue {
                        depth_stencil: vk::ClearDepthStencilValue {
                            depth: clear_depth,
                            stencil: 0,
                        },
                    });
                }
                let info = vk::RenderPassBeginInfo::default()
                    .render_pass(rp)
                    .framebuffer(fb)
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D { x: 0, y: 0 },
                        extent,
                    })
                    .clear_values(&clear_values);
                // SAFETY: `cb` is recording and `info` is complete.
                unsafe {
                    d.device
                        .cmd_begin_render_pass(cb, &info, vk::SubpassContents::INLINE)
                };
            }
            Command::EndRenderPass => unsafe { d.device.cmd_end_render_pass(cb) },
            Command::TransitionTexture { allocation, usage } => {
                d.record_image_usage(cb, (allocation.offset(), allocation.size()), usage)
                    .map_err(|_| SurfaceError::Backend("transition of an unregistered texture"))?;
            }
            Command::CopyTexture {
                src,
                dst,
                width,
                height,
            } => {
                d.record_image_copy(
                    cb,
                    (src.offset(), src.size()),
                    (dst.offset(), dst.size()),
                    (width, height),
                )
                .map_err(|_| SurfaceError::Backend("copy of an unregistered or incompatible texture"))?;
            }
            Command::BeginComputePass | Command::EndComputePass => {
                return Err(SurfaceError::Backend("compute passes are not implemented"));
            }
            Command::BindPipeline { pipeline } => {
                let (native_pipeline, layout) = {
                    let reg = d.registry.borrow();
                    let entry = reg
                        .pipelines
                        .get(&pipeline)
                        .ok_or(SurfaceError::Backend("pipeline not registered"))?;
                    (entry.pipeline, entry.layout)
                };
                pipeline_layout = layout;
                // SAFETY: recording; the pipeline belongs to this device.
                unsafe {
                    d.device.cmd_bind_pipeline(
                        cb,
                        vk::PipelineBindPoint::GRAPHICS,
                        native_pipeline,
                    )
                };
            }
            Command::BindVertexBuffer { slot, allocation } => {
                let buffer = buffer_for(d, (allocation.offset(), allocation.size()))?;
                // SAFETY: recording; the buffer is registered and alive.
                unsafe { d.device.cmd_bind_vertex_buffers(cb, slot, &[buffer], &[0]) };
            }
            Command::BindIndexBuffer {
                allocation,
                index_type,
            } => {
                let buffer = buffer_for(d, (allocation.offset(), allocation.size()))?;
                let ty = match index_type {
                    IndexType::U16 => vk::IndexType::UINT16,
                    IndexType::U32 => vk::IndexType::UINT32,
                };
                // SAFETY: as above.
                unsafe { d.device.cmd_bind_index_buffer(cb, buffer, 0, ty) };
            }
            Command::BindGroup { set, group } => {
                let descriptor = {
                    let reg = d.registry.borrow();
                    *reg.bind_groups
                        .get(&group)
                        .ok_or(SurfaceError::Backend("bind group not registered"))?
                };
                // SAFETY: recording; the layout comes from the bound pipeline.
                unsafe {
                    d.device.cmd_bind_descriptor_sets(
                        cb,
                        vk::PipelineBindPoint::GRAPHICS,
                        pipeline_layout,
                        set,
                        &[descriptor],
                        &[],
                    )
                };
            }
            Command::SetStencilReference { value } => unsafe {
                d.device
                    .cmd_set_stencil_reference(cb, vk::StencilFaceFlags::FRONT_AND_BACK, value)
            },
            Command::Draw {
                first_vertex,
                vertices,
                instances,
            } => unsafe {
                d.device
                    .cmd_draw(cb, vertices, instances, first_vertex, 0)
            },
            Command::DrawIndexed { indices, instances } => unsafe {
                d.device.cmd_draw_indexed(cb, indices, instances, 0, 0, 0)
            },
        }
    }
    Ok(())
}

fn buffer_for(d: &Device, key: (u64, u64)) -> Result<vk::Buffer, SurfaceError> {
    d.registry
        .borrow()
        .buffers
        .get(&key)
        .copied()
        .ok_or(SurfaceError::Backend("buffer not registered"))
}

impl SwapchainBackend for VulkanSwapchain {
    fn image_count(&self) -> u32 {
        self.chain.views.len() as u32
    }

    fn acquire_next_image(&mut self) -> Result<u32, SurfaceError> {
        let d = self.device.clone();
        // SAFETY: the fence and swapchain belong to this device.
        unsafe {
            d.device
                .wait_for_fences(&[self.in_flight], true, u64::MAX)
                .map_err(backend_error("vkWaitForFences"))?;
            let (index, _suboptimal) = d
                .swapchain_loader
                .acquire_next_image(
                    self.chain.swapchain,
                    u64::MAX,
                    self.image_available,
                    vk::Fence::null(),
                )
                .map_err(backend_error(
                    "vkAcquireNextImageKHR (recreate the swapchain on out-of-date)",
                ))?;
            ensures!(
                index < self.image_count(),
                "acquired image index must be inside the swapchain"
            );
            Ok(index)
        }
    }

    fn submit(&mut self, index: u32, commands: &CommandBuffer) -> Result<(), SurfaceError> {
        let d = self.device.clone();
        // SAFETY: the fence belongs to this device and was waited on by `acquire_next_image`.
        unsafe { d.device.reset_fences(&[self.in_flight]) }
            .map_err(backend_error("vkResetFences"))?;
        self.record(index, commands)?;
        let wait = [self.image_available];
        let stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
        let cbs = [self.command_buffer];
        let signal = [self.render_finished[index as usize]];
        let submit = vk::SubmitInfo::default()
            .wait_semaphores(&wait)
            .wait_dst_stage_mask(&stages)
            .command_buffers(&cbs)
            .signal_semaphores(&signal);
        // SAFETY: every handle belongs to this device and the command buffer is fully recorded.
        unsafe {
            d.device
                .queue_submit(d.queue, std::slice::from_ref(&submit), self.in_flight)
                .map_err(backend_error("vkQueueSubmit"))
        }
    }

    fn present(&mut self, index: u32) -> Result<(), SurfaceError> {
        let d = self.device.clone();
        let wait = [self.render_finished[index as usize]];
        let swapchains = [self.chain.swapchain];
        let indices = [index];
        let info = vk::PresentInfoKHR::default()
            .wait_semaphores(&wait)
            .swapchains(&swapchains)
            .image_indices(&indices);
        // SAFETY: the queue and swapchain belong to this device.
        unsafe { d.swapchain_loader.queue_present(d.queue, &info) }
            .map(|_| ())
            .map_err(backend_error("vkQueuePresentKHR"))
    }

    fn recreate(&mut self, desc: &SwapchainDesc) -> Result<(), SurfaceError> {
        let d = self.device.clone();
        // SAFETY: waiting for the device to go idle has no preconditions.
        unsafe { d.device.device_wait_idle() }.map_err(backend_error("vkDeviceWaitIdle"))?;
        self.destroy_views_and_framebuffers();
        let old = self.chain.swapchain;
        self.chain = build_chain(&d, *desc, old)
            .map_err(|_| SurfaceError::Backend("swapchain recreation failed"))?;
        // The device is idle, so the old per-image semaphores are free to destroy.
        // SAFETY: each semaphore belongs to this device and nothing uses it now.
        for s in self.render_finished.drain(..) {
            unsafe { d.device.destroy_semaphore(s, None) };
        }
        self.render_finished = create_render_finished(&d, self.chain.views.len())
            .map_err(|_| SurfaceError::Backend("swapchain semaphore recreation failed"))?;
        Ok(())
    }
}

impl Drop for VulkanSwapchain {
    fn drop(&mut self) {
        // SAFETY: the device outlives the swapchain (it is held by an `Rc`), and the
        // device is idle before the objects below are destroyed.
        unsafe {
            let _ = self.device.device.device_wait_idle();
            self.destroy_views_and_framebuffers();
            self.device
                .swapchain_loader
                .destroy_swapchain(self.chain.swapchain, None);
            self.device
                .device
                .destroy_semaphore(self.image_available, None);
            for s in self.render_finished.drain(..) {
                self.device.device.destroy_semaphore(s, None);
            }
            self.device.device.destroy_fence(self.in_flight, None);
            self.device
                .device
                .free_command_buffers(self.device.command_pool, &[self.command_buffer]);
        }
    }
}
