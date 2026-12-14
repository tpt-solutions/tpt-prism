// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Vulkan swapchain: image views, synchronisation, command execution and presentation.

use std::collections::HashMap;
use std::rc::Rc;

use ash::vk;
use tpt_prism_command::{Command, CommandBuffer, IndexType};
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
    render_finished: vk::Semaphore,
    in_flight: vk::Fence,
}

/// The driver objects that depend on the swapchain size and format.
struct Chain {
    swapchain: vk::SwapchainKHR,
    views: Vec<vk::ImageView>,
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
    Ok(Chain {
        swapchain,
        views,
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
            let render_finished = device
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
        let (rp, attachment_count) = {
            let reg = self.device.registry.borrow();
            let entry = reg
                .render_passes
                .get(&render_pass)
                .ok_or(SurfaceError::Backend("render pass not registered"))?;
            (entry.render_pass, entry.attachment_count)
        };
        if attachment_count != 1 {
            return Err(SurfaceError::Backend(
                "swapchain passes must have exactly one colour attachment",
            ));
        }
        let attachments = [self.chain.views[index as usize]];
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

        let mut pipeline_layout = vk::PipelineLayout::null();
        for command in commands.commands() {
            match *command {
                Command::BeginRenderPass {
                    render_pass,
                    framebuffer: _,
                } => {
                    let fb = self.framebuffer(render_pass, index)?;
                    let (rp, clear) = {
                        let reg = d.registry.borrow();
                        let entry = reg
                            .render_passes
                            .get(&render_pass)
                            .ok_or(SurfaceError::Backend("render pass not registered"))?;
                        (entry.render_pass, entry.clear)
                    };
                    let clear_values = [vk::ClearValue {
                        color: vk::ClearColorValue { float32: clear },
                    }];
                    let info = vk::RenderPassBeginInfo::default()
                        .render_pass(rp)
                        .framebuffer(fb)
                        .render_area(vk::Rect2D {
                            offset: vk::Offset2D { x: 0, y: 0 },
                            extent: self.chain.extent,
                        })
                        .clear_values(&clear_values);
                    // SAFETY: `cb` is recording and `info` is complete.
                    unsafe {
                        d.device
                            .cmd_begin_render_pass(cb, &info, vk::SubpassContents::INLINE)
                    };
                }
                Command::EndRenderPass => unsafe { d.device.cmd_end_render_pass(cb) },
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
                    let buffer = buffer_for(&d, (allocation.offset(), allocation.size()))?;
                    // SAFETY: recording; the buffer is registered and alive.
                    unsafe { d.device.cmd_bind_vertex_buffers(cb, slot, &[buffer], &[0]) };
                }
                Command::BindIndexBuffer {
                    allocation,
                    index_type,
                } => {
                    let buffer = buffer_for(&d, (allocation.offset(), allocation.size()))?;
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
                Command::Draw {
                    vertices,
                    instances,
                } => unsafe { d.device.cmd_draw(cb, vertices, instances, 0, 0) },
                Command::DrawIndexed { indices, instances } => unsafe {
                    d.device.cmd_draw_indexed(cb, indices, instances, 0, 0, 0)
                },
            }
        }
        // SAFETY: recording was begun above.
        unsafe { d.device.end_command_buffer(cb) }.map_err(backend_error("vkEndCommandBuffer"))
    }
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
        let signal = [self.render_finished];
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
        let wait = [self.render_finished];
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
            self.device
                .device
                .destroy_semaphore(self.render_finished, None);
            self.device.device.destroy_fence(self.in_flight, None);
            self.device
                .device
                .free_command_buffers(self.device.command_pool, &[self.command_buffer]);
        }
    }
}
