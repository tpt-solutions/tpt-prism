// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Vulkan device bootstrap, host-visible memory and resource registration.
//!
//! The device owns one host-visible, coherent memory block. Every
//! [`StorageBuffer`] and [`Texture`] allocated from [`VulkanMemory`] is a
//! sub-range of that block. A native `VkBuffer` or `VkImage` is created for the
//! range on registration and bound at its offset. Ranges never overlap, so
//! resources never alias.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CStr;
use std::rc::Rc;

use ash::{khr, vk, Device as AshDevice, Entry, Instance};
use tpt_prism_command::{CommandBuffer, ImageUsage};
use tpt_prism_contracts::{ensures, requires};
use tpt_prism_image::memory::{
    Allocation, Bounds, GpuMemory, MemoryError, RangeAllocator, StorageBuffer,
};
use tpt_prism_image::{Format, Texture, TextureDesc, TEXTURE_ALIGNMENT};
use tpt_prism_pipeline::bindings::{BindGroup, BindGroupLayout, BindingResource, BindingType};
use tpt_prism_pipeline::{
    AttachmentDesc, BlendState, ColorWriteMask, CompareOp, CullMode, Framebuffer, FrontFace,
    GraphicsPipeline, LoadOp, RenderPass, RenderPassDesc, StencilFaceState, StencilOp, StoreOp,
    VertexFormat,
};
use tpt_prism_surface::WindowHandle;

use super::swapchain::record_commands;

use crate::GpuError;

/// Allocates a memory block of `bytes` from the first memory type that is in `type_bits`
/// and has the `wanted` flags. A block that must be mapped has no fallback. A device-local
/// block falls back to any usable type, which covers integrated GPUs.
fn allocate_block(
    device: &AshDevice,
    props: &vk::PhysicalDeviceMemoryProperties,
    type_bits: u32,
    wanted: vk::MemoryPropertyFlags,
    bytes: u64,
    map: bool,
) -> Result<Rc<MemoryBlock>, GpuError> {
    let usable = |flags: vk::MemoryPropertyFlags| {
        (0..props.memory_type_count).find(|&i| {
            type_bits & (1 << i) != 0
                && props.memory_types[i as usize]
                    .property_flags
                    .contains(flags)
        })
    };
    let memory_type = match usable(wanted) {
        Some(i) => i,
        None if !map => usable(vk::MemoryPropertyFlags::empty())
            .ok_or(GpuError::Binding("no memory type usable by images"))?,
        None => return Err(GpuError::Binding("no host-visible coherent memory type")),
    };
    let alloc_info = vk::MemoryAllocateInfo::default()
        .allocation_size(bytes)
        .memory_type_index(memory_type);
    // SAFETY: the memory type was chosen from this device's properties.
    let memory =
        unsafe { device.allocate_memory(&alloc_info, None) }.map_err(native("vkAllocateMemory"))?;
    let mapped = if map {
        // SAFETY: the block is host visible, `bytes` long, and not yet mapped.
        match unsafe { device.map_memory(memory, 0, bytes, vk::MemoryMapFlags::empty()) } {
            Ok(ptr) => ptr as *mut u8,
            Err(err) => {
                // SAFETY: `memory` was allocated above and is not mapped.
                unsafe { device.free_memory(memory, None) };
                return Err(native("vkMapMemory")(err));
            }
        }
    } else {
        std::ptr::null_mut()
    };
    Ok(Rc::new(MemoryBlock {
        memory,
        memory_type,
        mapped,
        ranges: RefCell::new(RangeAllocator::new(bytes)),
    }))
}

/// The memory types that every kind of image the backend creates can use.
fn image_type_bits(device: &AshDevice) -> Result<u32, GpuError> {
    let mut bits = u32::MAX;
    for format in [
        Format::Rgba8Unorm,
        Format::Depth32Float,
        Format::Depth24UnormStencil8,
    ] {
        let desc = TextureDesc {
            width: 1,
            height: 1,
            array_layers: 1,
            mip_levels: 1,
            format,
        };
        // SAFETY: the info is complete; the probe is destroyed before returning.
        let probe = unsafe { device.create_image(&image_info(&desc), None) }
            .map_err(native("vkCreateImage"))?;
        // SAFETY: `probe` is valid.
        bits &= unsafe { device.get_image_memory_requirements(probe) }.memory_type_bits;
        // SAFETY: `probe` was created above and is not bound.
        unsafe { device.destroy_image(probe, None) };
    }
    Ok(bits)
}

/// Maps a native call failure to [`GpuError::Native`].
pub(crate) fn native(call: &'static str) -> impl Fn(vk::Result) -> GpuError {
    move |result| GpuError::Native {
        call,
        code: result.as_raw(),
    }
}

/// A render pass known to the device.
pub(crate) struct RenderPassEntry {
    /// The variant for swapchain images: colour ends in the presentation layout.
    pub(crate) render_pass: vk::RenderPass,
    /// The variant for offscreen targets: attachments end in their attachment layouts.
    pub(crate) offscreen: vk::RenderPass,
    pub(crate) clear: [f32; 4],
    pub(crate) color_count: usize,
    /// Format of the depth attachment, if the pass has one.
    pub(crate) depth_format: Option<vk::Format>,
    /// Depth cleared by a `LoadOp::Clear` depth attachment.
    pub(crate) clear_depth: f32,
}

/// A pipeline known to the device.
pub(crate) struct PipelineEntry {
    pub(crate) pipeline: vk::Pipeline,
    pub(crate) layout: vk::PipelineLayout,
}

/// A texture known to the device.
pub(crate) struct ImageEntry {
    pub(crate) image: vk::Image,
    pub(crate) view: vk::ImageView,
    pub(crate) desc: tpt_prism_image::TextureDesc,
    /// Aspect of the image: depth for depth formats, colour otherwise.
    pub(crate) aspect: vk::ImageAspectFlags,
    /// Layout the image is in after the last command recorded for it.
    pub(crate) layout: vk::ImageLayout,
}

/// A framebuffer made from texture views, for offscreen passes such as shadow maps.
pub(crate) struct FramebufferEntry {
    pub(crate) framebuffer: vk::Framebuffer,
    pub(crate) extent: (u32, u32),
    /// Every attachment: its texture key `(offset, size)` and whether it is a depth attachment.
    pub(crate) attachments: Vec<((u64, u64), bool)>,
}

/// True for formats that are depth (and possibly stencil) attachments.
fn is_depth_format(format: Format) -> bool {
    matches!(format, Format::Depth32Float | Format::Depth24UnormStencil8)
}

/// The image create info for a texture: sampled, and an attachment when it has a
/// depth format.
fn image_info(desc: &TextureDesc) -> vk::ImageCreateInfo<'static> {
    vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(vk_format(desc.format))
        .extent(vk::Extent3D {
            width: desc.width,
            height: desc.height,
            depth: 1,
        })
        .mip_levels(desc.mip_levels)
        .array_layers(desc.array_layers)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(if is_depth_format(desc.format) {
            vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT
        } else {
            vk::ImageUsageFlags::SAMPLED
                | vk::ImageUsageFlags::TRANSFER_DST
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::COLOR_ATTACHMENT
        })
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
}

/// Native objects, keyed by the ids and allocation ranges that commands use.
#[derive(Default)]
pub(crate) struct Registry {
    pub(crate) render_passes: HashMap<u64, RenderPassEntry>,
    pub(crate) pipelines: HashMap<u64, PipelineEntry>,
    /// Keyed by allocation `(offset, size)`.
    pub(crate) buffers: HashMap<(u64, u64), vk::Buffer>,
    /// Keyed by allocation `(offset, size)`.
    pub(crate) images: HashMap<(u64, u64), ImageEntry>,
    /// Keyed by the framebuffer's content id.
    pub(crate) framebuffers: HashMap<u64, FramebufferEntry>,
    pub(crate) bind_groups: HashMap<u64, vk::DescriptorSet>,
    /// Descriptor set layouts, cached by their bindings and destroyed with the device.
    pub(crate) set_layouts: HashMap<Vec<(u32, i32)>, vk::DescriptorSetLayout>,
}

/// The host-visible memory block that backs all device resources.
pub(crate) struct MemoryBlock {
    pub(crate) memory: vk::DeviceMemory,
    pub(crate) memory_type: u32,
    pub(crate) mapped: *mut u8,
    pub(crate) ranges: RefCell<RangeAllocator>,
}

/// Handle to the device memory block. Implements [`GpuMemory`].
#[derive(Clone)]
pub struct VulkanMemory(pub(crate) Rc<MemoryBlock>);

impl GpuMemory for VulkanMemory {
    fn allocate(&mut self, size: u64, alignment: u64) -> Result<Allocation, MemoryError> {
        self.0.ranges.borrow_mut().allocate(size, alignment)
    }

    fn free(&mut self, allocation: Allocation) {
        self.0.ranges.borrow_mut().free(allocation);
    }

    fn map(&mut self, allocation: &Allocation) -> Result<&mut [u8], MemoryError> {
        if self.0.mapped.is_null() {
            return Err(MemoryError::NotMappable);
        }
        if !self.0.ranges.borrow().contains(allocation) {
            return Err(MemoryError::UnknownAllocation);
        }
        let capacity = self.0.ranges.borrow().bounds().capacity;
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

/// A Vulkan device bound to one window.
pub struct Device {
    // Kept alive so the loader library stays loaded while the instance exists.
    #[allow(dead_code)]
    pub(crate) entry: Entry,
    pub(crate) instance: Instance,
    pub(crate) surface_loader: khr::surface::Instance,
    pub(crate) swapchain_loader: khr::swapchain::Device,
    pub(crate) physical: vk::PhysicalDevice,
    pub(crate) device: AshDevice,
    pub(crate) queue: vk::Queue,
    pub(crate) surface: vk::SurfaceKHR,
    pub(crate) command_pool: vk::CommandPool,
    pub(crate) descriptor_pool: vk::DescriptorPool,
    pub(crate) sampler: vk::Sampler,
    pub(crate) memory: Rc<MemoryBlock>,
    pub(crate) image_memory: Rc<MemoryBlock>,
    pub(crate) registry: RefCell<Registry>,
}

fn vk_format(format: Format) -> vk::Format {
    match format {
        Format::Rgba8Unorm => vk::Format::R8G8B8A8_UNORM,
        Format::Rgba8UnormSrgb => vk::Format::R8G8B8A8_SRGB,
        Format::Bgra8Unorm => vk::Format::B8G8R8A8_UNORM,
        Format::Bgra8UnormSrgb => vk::Format::B8G8R8A8_SRGB,
        Format::Rgba16Float => vk::Format::R16G16B16A16_SFLOAT,
        Format::Rgba32Float => vk::Format::R32G32B32A32_SFLOAT,
        Format::Depth32Float => vk::Format::D32_SFLOAT,
        Format::Depth24UnormStencil8 => vk::Format::D24_UNORM_S8_UINT,
    }
}

fn vk_vertex_format(format: VertexFormat) -> vk::Format {
    match format {
        VertexFormat::Float32 => vk::Format::R32_SFLOAT,
        VertexFormat::Float32x2 => vk::Format::R32G32_SFLOAT,
        VertexFormat::Float32x3 => vk::Format::R32G32B32_SFLOAT,
        VertexFormat::Float32x4 => vk::Format::R32G32B32A32_SFLOAT,
        VertexFormat::Unorm8x4 => vk::Format::R8G8B8A8_UNORM,
    }
}

fn vk_compare(op: CompareOp) -> vk::CompareOp {
    match op {
        CompareOp::Never => vk::CompareOp::NEVER,
        CompareOp::Less => vk::CompareOp::LESS,
        CompareOp::LessEqual => vk::CompareOp::LESS_OR_EQUAL,
        CompareOp::Equal => vk::CompareOp::EQUAL,
        CompareOp::NotEqual => vk::CompareOp::NOT_EQUAL,
        CompareOp::GreaterEqual => vk::CompareOp::GREATER_OR_EQUAL,
        CompareOp::Greater => vk::CompareOp::GREATER,
        CompareOp::Always => vk::CompareOp::ALWAYS,
    }
}

fn vk_stencil_op(op: StencilOp) -> vk::StencilOp {
    match op {
        StencilOp::Keep => vk::StencilOp::KEEP,
        StencilOp::Zero => vk::StencilOp::ZERO,
        StencilOp::Replace => vk::StencilOp::REPLACE,
        StencilOp::IncrementClamp => vk::StencilOp::INCREMENT_AND_CLAMP,
        StencilOp::DecrementClamp => vk::StencilOp::DECREMENT_AND_CLAMP,
        StencilOp::IncrementWrap => vk::StencilOp::INCREMENT_AND_WRAP,
        StencilOp::DecrementWrap => vk::StencilOp::DECREMENT_AND_WRAP,
        StencilOp::Invert => vk::StencilOp::INVERT,
    }
}

fn descriptor_type(ty: BindingType) -> vk::DescriptorType {
    match ty {
        BindingType::SampledTexture => vk::DescriptorType::SAMPLED_IMAGE,
        BindingType::Sampler => vk::DescriptorType::SAMPLER,
        BindingType::UniformBuffer => vk::DescriptorType::UNIFORM_BUFFER,
    }
}

impl Device {
    /// Creates a device that presents to `window`, with a memory block of
    /// `memory_bytes`.
    ///
    /// # Errors
    /// Fails if the loader is missing, no adapter can present to the window,
    /// or the window kind is not supported on this platform yet.
    pub fn new(window: WindowHandle, memory_bytes: u64) -> Result<Rc<Device>, GpuError> {
        Self::create(Some(window), memory_bytes, memory_bytes)
    }

    /// Creates a device with no window and no swapchain, for offscreen rendering and
    /// [`Device::read_texture`].
    ///
    /// # Errors
    /// Fails if the loader is missing or the device has no suitable queue.
    pub fn new_headless(memory_bytes: u64) -> Result<Rc<Device>, GpuError> {
        Self::create(None, memory_bytes, memory_bytes)
    }

    /// `memory_bytes` sizes the host-visible block for buffers, and `image_bytes` the
    /// device-local block for textures.
    fn create(
        window: Option<WindowHandle>,
        memory_bytes: u64,
        image_bytes: u64,
    ) -> Result<Rc<Device>, GpuError> {
        // SAFETY: loading the system loader library has no preconditions beyond
        // the library being a Vulkan loader; failure is returned as an error.
        let entry = unsafe { Entry::load() }.map_err(|e| GpuError::Loader(e.to_string()))?;

        let app = vk::ApplicationInfo::default()
            .application_name(c"tpt-prism")
            .api_version(vk::API_VERSION_1_1);
        let mut instance_exts: Vec<*const std::ffi::c_char> = Vec::new();
        if let Some(window) = window {
            let window_ext = match window {
                WindowHandle::Win32 { .. } => khr::win32_surface::NAME,
                WindowHandle::Xlib { .. } => khr::xlib_surface::NAME,
                WindowHandle::Wayland { .. } => khr::wayland_surface::NAME,
                WindowHandle::AppKit { .. } => {
                    return Err(GpuError::Unsupported(
                        "Vulkan on macOS (use the Metal backend)",
                    ));
                }
            };
            instance_exts.push(khr::surface::NAME.as_ptr());
            instance_exts.push(window_ext.as_ptr());
        }
        let instance_info = vk::InstanceCreateInfo::default()
            .application_info(&app)
            .enabled_extension_names(&instance_exts);
        // SAFETY: `instance_info` and everything it points to live across the call.
        let instance =
            unsafe { entry.create_instance(&instance_info, None) }.map_err(|result| {
                if result == vk::Result::ERROR_INCOMPATIBLE_DRIVER {
                    // The loader is present but no installed driver (ICD) matches it, so this
                    // machine has no usable Vulkan. Report it like a missing loader.
                    GpuError::Loader(
                        "no Vulkan driver is installed (VK_ERROR_INCOMPATIBLE_DRIVER)".into(),
                    )
                } else {
                    native("vkCreateInstance")(result)
                }
            })?;

        let surface_loader = khr::surface::Instance::new(&entry, &instance);
        // SAFETY: the handles were validated as non-zero by `tpt_prism_surface::Surface`,
        // and the caller guarantees they name live platform objects.
        let surface = if let Some(window) = window {
            unsafe {
                match window {
                    WindowHandle::Win32 { hwnd, hinstance } => {
                        let loader = khr::win32_surface::Instance::new(&entry, &instance);
                        let info = vk::Win32SurfaceCreateInfoKHR::default()
                            .hinstance(hinstance as vk::HINSTANCE)
                            .hwnd(hwnd as vk::HWND);
                        loader.create_win32_surface(&info, None)
                    }
                    WindowHandle::Xlib { window, display } => {
                        let loader = khr::xlib_surface::Instance::new(&entry, &instance);
                        let info = vk::XlibSurfaceCreateInfoKHR::default()
                            .dpy(display as *mut vk::Display)
                            .window(window as vk::Window);
                        loader.create_xlib_surface(&info, None)
                    }
                    WindowHandle::Wayland { surface, display } => {
                        let loader = khr::wayland_surface::Instance::new(&entry, &instance);
                        let info = vk::WaylandSurfaceCreateInfoKHR::default()
                            .display(display as *mut vk::wl_display)
                            .surface(surface as *mut vk::wl_surface);
                        loader.create_wayland_surface(&info, None)
                    }
                    WindowHandle::AppKit { .. } => unreachable!("rejected above"),
                }
            }
            .map_err(native("vkCreate*SurfaceKHR"))?
        } else {
            vk::SurfaceKHR::null()
        };

        // SAFETY: the instance is valid for the lifetime of this call.
        let physicals = unsafe { instance.enumerate_physical_devices() }
            .map_err(native("vkEnumeratePhysicalDevices"))?;
        let mut best: Option<(i32, vk::PhysicalDevice, u32)> = None;
        for pd in physicals {
            // SAFETY: `pd` was returned by this instance.
            let families = unsafe { instance.get_physical_device_queue_family_properties(pd) };
            let props = unsafe { instance.get_physical_device_properties(pd) };
            for (index, family) in families.iter().enumerate() {
                let graphics = family.queue_flags.contains(vk::QueueFlags::GRAPHICS);
                // SAFETY: `pd` and `surface` belong to this instance.
                // Headless devices have no surface to present to, so any graphics queue will do.
                let present = surface == vk::SurfaceKHR::null()
                    || unsafe {
                        surface_loader.get_physical_device_surface_support(
                            pd,
                            index as u32,
                            surface,
                        )
                    }
                    .unwrap_or(false);
                if graphics && present {
                    let score = match props.device_type {
                        vk::PhysicalDeviceType::DISCRETE_GPU => 3,
                        vk::PhysicalDeviceType::INTEGRATED_GPU => 2,
                        _ => 1,
                    };
                    if best.is_none_or(|(s, _, _)| score > s) {
                        best = Some((score, pd, index as u32));
                    }
                    break;
                }
            }
        }
        let (_, physical, queue_family) = best.ok_or(GpuError::NoSuitableAdapter)?;

        let priorities = [1.0f32];
        let queue_info = vk::DeviceQueueCreateInfo::default()
            .queue_family_index(queue_family)
            .queue_priorities(&priorities);
        let device_exts = [khr::swapchain::NAME.as_ptr()];
        let device_info = vk::DeviceCreateInfo::default()
            .queue_create_infos(std::slice::from_ref(&queue_info))
            .enabled_extension_names(&device_exts);
        // SAFETY: `physical` came from this instance and the info outlives the call.
        let device = unsafe { instance.create_device(physical, &device_info, None) }
            .map_err(native("vkCreateDevice"))?;
        // SAFETY: the family index was checked above for this physical device.
        let queue = unsafe { device.get_device_queue(queue_family, 0) };
        let swapchain_loader = khr::swapchain::Device::new(&instance, &device);

        let pool_info = vk::CommandPoolCreateInfo::default()
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
            .queue_family_index(queue_family);
        // SAFETY: the device is valid and the info is complete.
        let command_pool = unsafe { device.create_command_pool(&pool_info, None) }
            .map_err(native("vkCreateCommandPool"))?;

        let pool_sizes = [
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::UNIFORM_BUFFER,
                descriptor_count: 1024,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLED_IMAGE,
                descriptor_count: 1024,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::SAMPLER,
                descriptor_count: 1024,
            },
        ];
        let descriptor_pool_info = vk::DescriptorPoolCreateInfo::default()
            .max_sets(1024)
            .pool_sizes(&pool_sizes);
        // SAFETY: as above.
        let descriptor_pool = unsafe { device.create_descriptor_pool(&descriptor_pool_info, None) }
            .map_err(native("vkCreateDescriptorPool"))?;

        // Linear filtering, clamp-to-edge, and only mip 0 (see `Sampler`).
        let sampler_info = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
            .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
            .max_lod(0.0);
        // SAFETY: as above.
        let sampler = unsafe { device.create_sampler(&sampler_info, None) }
            .map_err(native("vkCreateSampler"))?;

        // Choose a host-visible, coherent memory type that the probe buffer accepts.
        let probe_info = vk::BufferCreateInfo::default()
            .size(64)
            .usage(
                vk::BufferUsageFlags::VERTEX_BUFFER
                    | vk::BufferUsageFlags::INDEX_BUFFER
                    | vk::BufferUsageFlags::UNIFORM_BUFFER
                    | vk::BufferUsageFlags::TRANSFER_SRC
                    | vk::BufferUsageFlags::TRANSFER_DST,
            )
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        // SAFETY: as above; the probe is destroyed before returning.
        let probe =
            unsafe { device.create_buffer(&probe_info, None) }.map_err(native("vkCreateBuffer"))?;
        // SAFETY: `probe` is a valid buffer.
        let type_bits = unsafe { device.get_buffer_memory_requirements(probe) }.memory_type_bits;
        unsafe { device.destroy_buffer(probe, None) };
        // SAFETY: `physical` is valid for this instance.
        let mem_props = unsafe { instance.get_physical_device_memory_properties(physical) };
        // Buffers and readback staging: host-visible and mapped, so they can be written and read.
        let memory = allocate_block(
            &device,
            &mem_props,
            type_bits,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            memory_bytes,
            true,
        )?;
        // Textures: device-local. Discrete GPUs do not let images live in host-visible memory,
        // so this block is never mapped.
        let image_memory = allocate_block(
            &device,
            &mem_props,
            image_type_bits(&device)?,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
            image_bytes,
            false,
        )?;

        Ok(Rc::new(Device {
            entry,
            instance,
            surface_loader,
            swapchain_loader,
            physical,
            device,
            queue,
            surface,
            command_pool,
            descriptor_pool,
            sampler,
            memory,
            image_memory,
            registry: RefCell::new(Registry::default()),
        }))
    }

    /// The host-visible memory block. Allocate buffers from it. Textures need
    /// [`Device::texture_memory`].
    pub fn memory(&self) -> VulkanMemory {
        VulkanMemory(self.memory.clone())
    }

    /// The device-local memory block. Allocate textures from it. It cannot be mapped.
    pub fn texture_memory(&self) -> VulkanMemory {
        VulkanMemory(self.image_memory.clone())
    }

    /// Registers a render pass so pipelines and framebuffers can use it.
    ///
    /// # Errors
    /// Fails if the native call fails.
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
        // Two variants with the same attachments, so they are compatible with each other.
        let render_pass = create_native_pass(&self.device, desc, false)?;
        let offscreen = create_native_pass(&self.device, desc, true)?;
        self.registry.borrow_mut().render_passes.insert(
            pass.id(),
            RenderPassEntry {
                render_pass,
                offscreen,
                clear: desc.clear_color,
                color_count: desc.color_attachments.len(),
                depth_format: desc.depth_attachment.map(|depth| vk_format(depth.format)),
                clear_depth: desc.clear_depth,
            },
        );
        Ok(())
    }

    /// Registers a storage buffer's range with the device.
    ///
    /// # Errors
    /// Fails if the range does not satisfy the driver's alignment or size needs.
    pub fn register_buffer(&self, buffer: &StorageBuffer) -> Result<(), GpuError> {
        let allocation = buffer.allocation();
        let key = (allocation.offset(), allocation.size());
        if self.registry.borrow().buffers.contains_key(&key) {
            return Ok(());
        }
        let info = vk::BufferCreateInfo::default()
            .size(allocation.size())
            .usage(
                vk::BufferUsageFlags::VERTEX_BUFFER
                    | vk::BufferUsageFlags::INDEX_BUFFER
                    | vk::BufferUsageFlags::UNIFORM_BUFFER
                    | vk::BufferUsageFlags::TRANSFER_SRC
                    | vk::BufferUsageFlags::TRANSFER_DST,
            )
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        // SAFETY: the info is complete.
        let vk_buffer =
            unsafe { self.device.create_buffer(&info, None) }.map_err(native("vkCreateBuffer"))?;
        // SAFETY: `vk_buffer` is valid.
        let req = unsafe { self.device.get_buffer_memory_requirements(vk_buffer) };
        self.check_binding(&self.memory, &req, allocation, buffer.alignment())?;
        // SAFETY: the range was checked against the requirements and is exclusively
        // owned by this buffer (ranges never overlap).
        unsafe {
            self.device
                .bind_buffer_memory(vk_buffer, self.memory.memory, allocation.offset())
        }
        .map_err(native("vkBindBufferMemory"))?;
        self.registry.borrow_mut().buffers.insert(key, vk_buffer);
        Ok(())
    }

    /// Checks that `allocation` can hold a resource with `req`.
    fn check_binding(
        &self,
        block: &MemoryBlock,
        req: &vk::MemoryRequirements,
        allocation: Allocation,
        min_alignment: u64,
    ) -> Result<(), GpuError> {
        if req.memory_type_bits & (1 << block.memory_type) == 0 {
            return Err(GpuError::Binding(
                "memory type not usable for this resource",
            ));
        }
        if allocation.offset() % req.alignment != 0 || allocation.offset() % min_alignment != 0 {
            return Err(GpuError::Binding(
                "allocation offset violates driver alignment",
            ));
        }
        if req.size > allocation.size() {
            return Err(GpuError::Binding(
                "allocation is smaller than the driver requires",
            ));
        }
        Ok(())
    }

    /// Bytes the driver needs for a texture described by `desc`, which can exceed
    /// its texel count (depth images carry compression metadata). Pass the result to
    /// `Texture::new_with_bytes` so the allocation is large enough to bind.
    ///
    /// # Errors
    /// Fails if the probe image cannot be created.
    pub fn texture_bytes(&self, desc: &TextureDesc) -> Result<u64, GpuError> {
        // SAFETY: the info is complete.
        let probe = unsafe { self.device.create_image(&image_info(desc), None) }
            .map_err(native("vkCreateImage"))?;
        // SAFETY: `probe` is valid and is destroyed below, unbound.
        let size = unsafe { self.device.get_image_memory_requirements(probe) }.size;
        // SAFETY: `probe` was created above and is not used again.
        unsafe { self.device.destroy_image(probe, None) };
        Ok(size)
    }

    /// Registers a texture: creates the image in its allocation and a full view.
    ///
    /// # Errors
    /// Fails if the texture does not fit the driver's requirements.
    pub fn register_texture(&self, texture: &Texture) -> Result<(), GpuError> {
        let allocation = texture.allocation();
        let key = (allocation.offset(), allocation.size());
        let desc = texture.desc();
        if self.registry.borrow().images.contains_key(&key) {
            return Ok(());
        }
        let info = image_info(&desc);
        // SAFETY: the info is complete.
        let image =
            unsafe { self.device.create_image(&info, None) }.map_err(native("vkCreateImage"))?;
        // SAFETY: `image` is valid.
        let req = unsafe { self.device.get_image_memory_requirements(image) };
        if let Err(err) =
            self.check_binding(&self.image_memory, &req, allocation, TEXTURE_ALIGNMENT)
        {
            // SAFETY: `image` was created above and is not registered or bound.
            unsafe { self.device.destroy_image(image, None) };
            return Err(err);
        }
        // SAFETY: the range was checked against the requirements and is exclusively owned.
        unsafe {
            self.device
                .bind_image_memory(image, self.image_memory.memory, allocation.offset())
        }
        .map_err(native("vkBindImageMemory"))?;

        let aspect = match desc.format {
            Format::Depth32Float => vk::ImageAspectFlags::DEPTH,
            Format::Depth24UnormStencil8 => {
                vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL
            }
            _ => vk::ImageAspectFlags::COLOR,
        };
        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(if desc.array_layers > 1 {
                vk::ImageViewType::TYPE_2D_ARRAY
            } else {
                vk::ImageViewType::TYPE_2D
            })
            .format(vk_format(desc.format))
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: aspect,
                base_mip_level: 0,
                level_count: desc.mip_levels,
                base_array_layer: 0,
                layer_count: desc.array_layers,
            });
        // SAFETY: `image` is valid and bound.
        let view = unsafe { self.device.create_image_view(&view_info, None) }
            .map_err(native("vkCreateImageView"))?;
        self.registry.borrow_mut().images.insert(
            key,
            ImageEntry {
                image,
                view,
                desc,
                aspect,
                layout: vk::ImageLayout::UNDEFINED,
            },
        );
        Ok(())
    }

    /// Registers a framebuffer made from views of registered textures. The render pass
    /// must be registered too. Ids are content hashes, so a framebuffer that is already
    /// registered is not created again.
    ///
    /// # Errors
    /// Fails if a view's texture is not registered or a native call fails.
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
        let views = framebuffer.views();
        if views.is_empty() {
            return Err(GpuError::Binding("framebuffer has no views"));
        }
        let (rp, attachments, keys) = {
            let reg = self.registry.borrow();
            let rp = reg
                .render_passes
                .get(&pass.id())
                .ok_or(GpuError::NotRegistered {
                    kind: "render pass",
                })?
                .render_pass;
            let mut attachments = Vec::with_capacity(views.len());
            let mut keys = Vec::with_capacity(views.len());
            for view in views {
                let a = view.texture().allocation();
                let key = (a.offset(), a.size());
                let entry = reg
                    .images
                    .get(&key)
                    .ok_or(GpuError::NotRegistered { kind: "texture" })?;
                attachments.push(entry.view);
                keys.push((key, entry.aspect.contains(vk::ImageAspectFlags::DEPTH)));
            }
            (rp, attachments, keys)
        };
        let extent = framebuffer.extent();
        let info = vk::FramebufferCreateInfo::default()
            .render_pass(rp)
            .attachments(&attachments)
            .width(extent.0)
            .height(extent.1)
            .layers(1);
        // SAFETY: the render pass and views belong to this device and are alive.
        let fb = unsafe { self.device.create_framebuffer(&info, None) }
            .map_err(native("vkCreateFramebuffer"))?;
        self.registry.borrow_mut().framebuffers.insert(
            framebuffer.id(),
            FramebufferEntry {
                framebuffer: fb,
                extent,
                attachments: keys,
            },
        );
        Ok(())
    }

    /// Records a layout change for a registered texture and updates its tracked
    /// layout. The barrier covers all commands before and after it, which is simple
    /// and correct between passes.
    ///
    /// # Errors
    /// Fails if the texture is not registered.
    pub(crate) fn record_image_usage(
        &self,
        cb: vk::CommandBuffer,
        key: (u64, u64),
        usage: ImageUsage,
    ) -> Result<(), GpuError> {
        let mut reg = self.registry.borrow_mut();
        let entry = reg
            .images
            .get_mut(&key)
            .ok_or(GpuError::NotRegistered { kind: "texture" })?;
        let new_layout = match usage {
            ImageUsage::DepthTarget => vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
            ImageUsage::ColorTarget => vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
            ImageUsage::ShaderRead => vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        };
        if entry.layout == new_layout {
            return Ok(());
        }
        let all_memory = vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE;
        let barrier = vk::ImageMemoryBarrier::default()
            .old_layout(entry.layout)
            .new_layout(new_layout)
            .src_access_mask(all_memory)
            .dst_access_mask(all_memory)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(entry.image)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: entry.aspect,
                base_mip_level: 0,
                level_count: entry.desc.mip_levels,
                base_array_layer: 0,
                layer_count: entry.desc.array_layers,
            });
        // SAFETY: `cb` is recording; the image and barrier belong to this device.
        unsafe {
            self.device.cmd_pipeline_barrier(
                cb,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier],
            );
        }
        entry.layout = new_layout;
        Ok(())
    }

    /// Records a copy of the top-left `(width, height)` texels of mip 0, layer 0 from `src`
    /// to `dst`. Both images must be colour images of the same format, at least that large.
    /// Each image is moved to transfer layouts for the copy and then back to the layout it
    /// had before, which is what the registry records afterwards.
    pub(crate) fn record_image_copy(
        &self,
        cb: vk::CommandBuffer,
        src: (u64, u64),
        dst: (u64, u64),
        (width, height): (u32, u32),
    ) -> Result<(), GpuError> {
        if src == dst {
            return Err(GpuError::Binding(
                "copy source and destination are the same texture",
            ));
        }
        let mut reg = self.registry.borrow_mut();
        // `src != dst` (checked above), so these are two distinct entries. Both are only read
        // until the new layouts are written back at the end.
        let (Some(src_entry), Some(dst_entry)) = (reg.images.get(&src), reg.images.get(&dst))
        else {
            return Err(GpuError::NotRegistered { kind: "texture" });
        };
        for entry in [src_entry, dst_entry] {
            if entry.aspect != vk::ImageAspectFlags::COLOR {
                return Err(GpuError::Unsupported("copy of a depth texture"));
            }
        }
        if src_entry.desc.format != dst_entry.desc.format {
            return Err(GpuError::Unsupported(
                "copy between textures of different formats",
            ));
        }
        for entry in [src_entry, dst_entry] {
            if width > entry.desc.width || height > entry.desc.height {
                return Err(GpuError::Binding("copy extent is larger than a texture"));
            }
        }
        // An image that was never drawn to has no layout to return to, so it returns to the
        // colour attachment layout, as in `copy_to_staging`.
        let restore = |layout: vk::ImageLayout| {
            if layout == vk::ImageLayout::UNDEFINED {
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
            } else {
                layout
            }
        };
        let (src_before, dst_before) = (src_entry.layout, dst_entry.layout);
        let (src_after, dst_after) = (restore(src_before), restore(dst_before));
        let all_memory = vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE;
        let barrier = |image: vk::Image, aspect: vk::ImageAspectFlags, old, new| {
            vk::ImageMemoryBarrier::default()
                .old_layout(old)
                .new_layout(new)
                .src_access_mask(all_memory)
                .dst_access_mask(all_memory)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .image(image)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: aspect,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                })
        };
        let region = vk::ImageCopy::default()
            .src_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .dst_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            });
        let (src_image, dst_image) = (src_entry.image, dst_entry.image);
        let color = vk::ImageAspectFlags::COLOR;
        // SAFETY: `cb` is recording; both images belong to this device and are in the
        // layouts the barriers name; the region lies inside both images.
        unsafe {
            self.device.cmd_pipeline_barrier(
                cb,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[
                    barrier(
                        src_image,
                        color,
                        src_before,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    ),
                    barrier(
                        dst_image,
                        color,
                        dst_before,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    ),
                ],
            );
            self.device.cmd_copy_image(
                cb,
                src_image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                dst_image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
            self.device.cmd_pipeline_barrier(
                cb,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[
                    barrier(
                        src_image,
                        color,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        src_after,
                    ),
                    barrier(
                        dst_image,
                        color,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        dst_after,
                    ),
                ],
            );
        }
        // Both entries were found above, and `src != dst`, so these lookups succeed.
        reg.images
            .get_mut(&src)
            .expect("source texture is registered")
            .layout = src_after;
        reg.images
            .get_mut(&dst)
            .expect("destination texture is registered")
            .layout = dst_after;
        Ok(())
    }

    /// Uploads mip 0 of `texture` from `staging`, then leaves the texture ready for sampling.
    ///
    /// `staging` must already hold the texels row by row, tightly packed, for
    /// all array layers. Only mip 0 is written; the sampler reads mip 0 only.
    ///
    /// # Errors
    /// Fails if the texture or the staging buffer is not registered.
    pub fn upload_texture(
        &self,
        texture: &Texture,
        staging: &StorageBuffer,
    ) -> Result<(), GpuError> {
        let image_key = (texture.allocation().offset(), texture.allocation().size());
        let buffer_key = (staging.allocation().offset(), staging.allocation().size());
        let (image, desc) = {
            let reg = self.registry.borrow();
            let entry = reg
                .images
                .get(&image_key)
                .ok_or(GpuError::NotRegistered { kind: "texture" })?;
            let buffer = *reg
                .buffers
                .get(&buffer_key)
                .ok_or(GpuError::NotRegistered {
                    kind: "staging buffer",
                })?;
            (entry.image, (entry.desc, buffer))
        };
        let (desc, staging_buffer) = desc;
        let all_layers = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: desc.mip_levels,
            base_array_layer: 0,
            layer_count: desc.array_layers,
        };
        let to_transfer = vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .src_access_mask(vk::AccessFlags::empty())
            .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(all_layers);
        let to_sampled = vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(all_layers);
        let copy = vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: desc.array_layers,
            })
            .image_extent(vk::Extent3D {
                width: desc.width,
                height: desc.height,
                depth: 1,
            });
        self.one_time_commands(|cb| unsafe {
            // SAFETY: `cb` is recording; every handle is valid for this device.
            self.device.cmd_pipeline_barrier(
                cb,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_transfer],
            );
            self.device.cmd_copy_buffer_to_image(
                cb,
                staging_buffer,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[copy],
            );
            self.device.cmd_pipeline_barrier(
                cb,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_sampled],
            );
        })?;
        // The image is now in the sampled layout. Record it, so later transitions start from it.
        if let Some(entry) = self.registry.borrow_mut().images.get_mut(&image_key) {
            entry.layout = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        }
        Ok(())
    }

    /// Records and runs one command buffer, waiting for it to finish.
    pub(crate) fn one_time_commands(
        &self,
        record: impl FnOnce(vk::CommandBuffer),
    ) -> Result<(), GpuError> {
        let alloc = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.command_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        // SAFETY: the pool belongs to this device and queue family.
        let cb = unsafe { self.device.allocate_command_buffers(&alloc) }
            .map_err(native("vkAllocateCommandBuffers"))?[0];
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: `cb` was just allocated and is not in use.
        unsafe { self.device.begin_command_buffer(cb, &begin) }
            .map_err(native("vkBeginCommandBuffer"))?;
        record(cb);
        // SAFETY: recording was begun above.
        unsafe { self.device.end_command_buffer(cb) }.map_err(native("vkEndCommandBuffer"))?;
        let submit = vk::SubmitInfo::default().command_buffers(std::slice::from_ref(&cb));
        // SAFETY: the queue and command buffer belong to this device.
        unsafe {
            self.device
                .queue_submit(self.queue, std::slice::from_ref(&submit), vk::Fence::null())
                .map_err(native("vkQueueSubmit"))?;
            self.device
                .queue_wait_idle(self.queue)
                .map_err(native("vkQueueWaitIdle"))?;
            self.device.free_command_buffers(self.command_pool, &[cb]);
        }
        Ok(())
    }

    /// Records `commands` and runs them to completion on this device. Every pass must
    /// target an offscreen framebuffer registered with [`Device::register_framebuffer`].
    ///
    /// # Errors
    /// Fails if a command refers to an unregistered resource, a pass has no offscreen
    /// framebuffer, or a native call fails.
    pub fn execute(&self, commands: &CommandBuffer) -> Result<(), GpuError> {
        self.run_one_time(|cb| {
            record_commands(self, cb, commands, |_| {
                Err(tpt_prism_surface::SurfaceError::Backend(
                    "pass without an offscreen framebuffer",
                ))
            })
            .map_err(surface_to_gpu)
        })
    }

    /// Copies the first level and layer of a registered colour texture into host memory and
    /// returns its texels row by row, four bytes each. The device is idle when this returns.
    ///
    /// # Errors
    /// Fails if the texture is not registered, is not a four-byte colour format, there is
    /// no room for the staging copy, or a native call fails.
    pub fn read_texture(&self, texture: &Texture) -> Result<Vec<u8>, GpuError> {
        let key = (texture.allocation().offset(), texture.allocation().size());
        let (image, desc, old_layout) = {
            let reg = self.registry.borrow();
            let entry = reg
                .images
                .get(&key)
                .ok_or(GpuError::NotRegistered { kind: "texture" })?;
            (entry.image, entry.desc, entry.layout)
        };
        if desc.format.is_depth() {
            return Err(GpuError::Unsupported("readback of a depth texture"));
        }
        let (width, height) = (desc.width, desc.height);
        let size = u64::from(width) * u64::from(height) * desc.format.bytes_per_texel();
        let staging = self
            .memory
            .ranges
            .borrow_mut()
            // Round up: a buffer's memory requirement can exceed a tiny texture's texel count.
            .allocate(size.max(256).next_multiple_of(256), 256)
            .map_err(|_| GpuError::Binding("no room for the readback staging copy"))?;
        let result = self.copy_to_staging(key, image, (width, height), old_layout, staging, size);
        self.memory.ranges.borrow_mut().free(staging);
        result
    }

    /// Copies an image into a buffer on the staging range and reads the bytes back.
    fn copy_to_staging(
        &self,
        key: (u64, u64),
        image: vk::Image,
        (width, height): (u32, u32),
        old: vk::ImageLayout,
        staging: Allocation,
        size: u64,
    ) -> Result<Vec<u8>, GpuError> {
        let info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(vk::BufferUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        // SAFETY: the info is complete.
        let buffer =
            unsafe { self.device.create_buffer(&info, None) }.map_err(native("vkCreateBuffer"))?;
        // SAFETY: `buffer` is valid.
        let req = unsafe { self.device.get_buffer_memory_requirements(buffer) };
        if req.size > staging.size() || staging.offset() % req.alignment.max(1) != 0 {
            // SAFETY: `buffer` was created above and is not bound.
            unsafe { self.device.destroy_buffer(buffer, None) };
            return Err(GpuError::Binding(
                "readback staging range does not fit the buffer",
            ));
        }
        // SAFETY: the range was checked against the requirements and is exclusively owned.
        if let Err(err) = unsafe {
            self.device
                .bind_buffer_memory(buffer, self.memory.memory, staging.offset())
        } {
            // SAFETY: `buffer` was created above and is not bound.
            unsafe { self.device.destroy_buffer(buffer, None) };
            return Err(native("vkBindBufferMemory")(err));
        }
        // The image goes back to the layout it had. An image that was never drawn to has no
        // layout to return to, so it is left as a colour attachment.
        let after = if old == vk::ImageLayout::UNDEFINED {
            vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL
        } else {
            old
        };
        let color = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let copied = self.run_one_time(|cb| {
            let to_src = vk::ImageMemoryBarrier::default()
                .image(image)
                .old_layout(old)
                .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .src_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                .subresource_range(color);
            let back = vk::ImageMemoryBarrier::default()
                .image(image)
                .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .new_layout(after)
                .src_access_mask(vk::AccessFlags::TRANSFER_READ)
                .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
                .subresource_range(color);
            let region = vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_extent(vk::Extent3D {
                    width,
                    height,
                    depth: 1,
                });
            // SAFETY: recording; every handle belongs to this device and is alive.
            unsafe {
                self.device.cmd_pipeline_barrier(
                    cb,
                    vk::PipelineStageFlags::ALL_COMMANDS,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[to_src],
                );
                self.device.cmd_copy_image_to_buffer(
                    cb,
                    image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    buffer,
                    &[region],
                );
                self.device.cmd_pipeline_barrier(
                    cb,
                    vk::PipelineStageFlags::TRANSFER,
                    vk::PipelineStageFlags::ALL_COMMANDS,
                    vk::DependencyFlags::empty(),
                    &[],
                    &[],
                    &[back],
                );
            }
            Ok(())
        });
        if let Err(err) = copied {
            // SAFETY: the buffer is not in use: the submission failed or never happened.
            unsafe { self.device.destroy_buffer(buffer, None) };
            return Err(err);
        }
        if let Some(entry) = self.registry.borrow_mut().images.get_mut(&key) {
            entry.layout = after;
        }
        let mut out = vec![0u8; size as usize];
        // SAFETY: the queue has gone idle, so the copy is complete. The staging range lies in
        // the mapped block, and the block is host coherent, so no invalidation is needed.
        unsafe {
            std::ptr::copy_nonoverlapping(
                self.memory.mapped.add(staging.offset() as usize),
                out.as_mut_ptr(),
                size as usize,
            );
        }
        // SAFETY: the queue is idle, so the buffer is no longer in use.
        unsafe { self.device.destroy_buffer(buffer, None) };
        Ok(out)
    }

    /// Records with `record`, submits the buffer and waits for the queue to go idle. If
    /// recording fails nothing is submitted.
    fn run_one_time(
        &self,
        record: impl FnOnce(vk::CommandBuffer) -> Result<(), GpuError>,
    ) -> Result<(), GpuError> {
        let alloc = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.command_pool)
            .level(vk::CommandBufferLevel::PRIMARY)
            .command_buffer_count(1);
        // SAFETY: the pool belongs to this device and queue family.
        let cb = unsafe { self.device.allocate_command_buffers(&alloc) }
            .map_err(native("vkAllocateCommandBuffers"))?[0];
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: `cb` was just allocated and is not in use.
        let recorded = unsafe { self.device.begin_command_buffer(cb, &begin) }
            .map_err(native("vkBeginCommandBuffer"))
            .and_then(|()| record(cb))
            .and_then(|()| {
                // SAFETY: recording was begun above.
                unsafe { self.device.end_command_buffer(cb) }.map_err(native("vkEndCommandBuffer"))
            });
        if let Err(err) = recorded {
            // SAFETY: `cb` came from this pool and was never submitted.
            unsafe { self.device.free_command_buffers(self.command_pool, &[cb]) };
            return Err(err);
        }
        let submit = vk::SubmitInfo::default().command_buffers(std::slice::from_ref(&cb));
        // SAFETY: the queue and command buffer belong to this device.
        let result = unsafe {
            self.device
                .queue_submit(self.queue, std::slice::from_ref(&submit), vk::Fence::null())
                .map_err(native("vkQueueSubmit"))
                .and_then(|()| {
                    self.device
                        .queue_wait_idle(self.queue)
                        .map_err(native("vkQueueWaitIdle"))
                })
        };
        // SAFETY: the queue is idle, so the buffer is no longer in use.
        unsafe { self.device.free_command_buffers(self.command_pool, &[cb]) };
        result
    }

    /// Registers a graphics pipeline. Its render pass must already be registered.
    ///
    /// # Errors
    /// Fails if the render pass is unknown or a native call fails.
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
        let (render_pass, color_count) = {
            let reg = self.registry.borrow();
            let rp = reg.render_passes.get(&pipeline.render_pass_id()).ok_or(
                GpuError::NotRegistered {
                    kind: "render pass",
                },
            )?;
            (rp.render_pass, rp.color_count)
        };

        let vs = shader_module(&self.device, desc.vertex_shader.spirv, "vertex shader")?;
        let fs = match shader_module(&self.device, desc.fragment_shader.spirv, "fragment shader") {
            Ok(module) => module,
            Err(e) => {
                // SAFETY: `vs` was created above and is not used by anything else yet.
                unsafe { self.device.destroy_shader_module(vs, None) };
                return Err(e);
            }
        };

        let mut set_layouts = Vec::new();
        for layout in &desc.bind_group_layouts {
            set_layouts.push(self.set_layout_for(layout)?);
        }
        let pipeline_layout_info =
            vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts);
        // SAFETY: the set layouts are valid for this device.
        let layout = unsafe {
            self.device
                .create_pipeline_layout(&pipeline_layout_info, None)
        }
        .map_err(native("vkCreatePipelineLayout"))?;

        let entry = c"main";
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(vs)
                .name(entry),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(fs)
                .name(entry),
        ];

        let bindings: Vec<vk::VertexInputBindingDescription> = desc
            .vertex_input
            .bindings
            .iter()
            .map(|b| vk::VertexInputBindingDescription {
                binding: b.binding,
                stride: b.stride,
                input_rate: vk::VertexInputRate::VERTEX,
            })
            .collect();
        let attributes: Vec<vk::VertexInputAttributeDescription> = desc
            .vertex_input
            .attributes
            .iter()
            .map(|a| vk::VertexInputAttributeDescription {
                location: a.location,
                binding: a.binding,
                format: vk_vertex_format(a.format),
                offset: a.offset,
            })
            .collect();
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&bindings)
            .vertex_attribute_descriptions(&attributes);
        let input_assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_LIST);

        let viewport = vk::Viewport {
            x: desc.viewport.x,
            y: desc.viewport.y,
            width: desc.viewport.width,
            height: desc.viewport.height,
            min_depth: desc.viewport.min_depth,
            max_depth: desc.viewport.max_depth,
        };
        let scissor = vk::Rect2D {
            offset: vk::Offset2D {
                x: desc.scissor.x,
                y: desc.scissor.y,
            },
            extent: vk::Extent2D {
                width: desc.scissor.width,
                height: desc.scissor.height,
            },
        };
        let viewports = [viewport];
        let scissors = [scissor];
        let viewport_state = vk::PipelineViewportStateCreateInfo::default()
            .viewports(&viewports)
            .scissors(&scissors);

        let raster = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(match desc.rasterization.cull_mode {
                CullMode::None => vk::CullModeFlags::NONE,
                CullMode::Front => vk::CullModeFlags::FRONT,
                CullMode::Back => vk::CullModeFlags::BACK,
            })
            .front_face(match desc.rasterization.front_face {
                FrontFace::Ccw => vk::FrontFace::COUNTER_CLOCKWISE,
                FrontFace::Cw => vk::FrontFace::CLOCKWISE,
            })
            .line_width(1.0);
        let multisample = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);

        let write_mask = color_write_mask(desc.color_blend.write_mask);
        let blend_attachment = match desc.color_blend.blend {
            BlendState::Disabled => vk::PipelineColorBlendAttachmentState::default()
                .color_write_mask(write_mask)
                .blend_enable(false),
            BlendState::SourceOver => vk::PipelineColorBlendAttachmentState::default()
                .color_write_mask(write_mask)
                .blend_enable(true)
                .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
                .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .color_blend_op(vk::BlendOp::ADD)
                .src_alpha_blend_factor(vk::BlendFactor::ONE)
                .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .alpha_blend_op(vk::BlendOp::ADD),
            BlendState::Premultiplied => vk::PipelineColorBlendAttachmentState::default()
                .color_write_mask(write_mask)
                .blend_enable(true)
                .src_color_blend_factor(vk::BlendFactor::ONE)
                .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .color_blend_op(vk::BlendOp::ADD)
                .src_alpha_blend_factor(vk::BlendFactor::ONE)
                .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .alpha_blend_op(vk::BlendOp::ADD),
        };
        let blend_attachments = vec![blend_attachment; color_count];
        let color_blend =
            vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_attachments);

        let depth_stencil = desc.depth_stencil.map(|ds| {
            let mut info = vk::PipelineDepthStencilStateCreateInfo::default()
                .depth_test_enable(ds.depth_test)
                .depth_write_enable(ds.depth_write)
                .depth_compare_op(vk_compare(ds.depth_compare));
            if let Some(stencil) = ds.stencil {
                let face = |f: StencilFaceState| vk::StencilOpState {
                    fail_op: vk_stencil_op(f.fail_op),
                    pass_op: vk_stencil_op(f.pass_op),
                    depth_fail_op: vk_stencil_op(f.depth_fail_op),
                    compare_op: vk_compare(f.compare),
                    compare_mask: u32::from(stencil.read_mask),
                    write_mask: u32::from(stencil.write_mask),
                    // The reference is dynamic: see `STENCIL_REFERENCE` below.
                    reference: 0,
                };
                info = info
                    .stencil_test_enable(true)
                    .front(face(stencil.front))
                    .back(face(stencil.back));
            }
            info
        });
        // Stencil tests take their reference value from the command buffer.
        let stencil_dynamic = [vk::DynamicState::STENCIL_REFERENCE];
        let dynamic_info =
            vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&stencil_dynamic);
        let has_stencil = desc.depth_stencil.is_some_and(|ds| ds.stencil.is_some());

        let mut info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&input_assembly)
            .viewport_state(&viewport_state)
            .rasterization_state(&raster)
            .multisample_state(&multisample)
            .color_blend_state(&color_blend)
            .layout(layout)
            .render_pass(render_pass)
            .subpass(0);
        if let Some(ds) = &depth_stencil {
            info = info.depth_stencil_state(ds);
        }
        if has_stencil {
            info = info.dynamic_state(&dynamic_info);
        }

        // SAFETY: every struct referenced by `info` lives until the call returns.
        let created = unsafe {
            self.device.create_graphics_pipelines(
                vk::PipelineCache::null(),
                std::slice::from_ref(&info),
                None,
            )
        };
        // SAFETY: the shader modules are no longer needed once the pipeline is created
        // (or creation failed).
        unsafe {
            self.device.destroy_shader_module(vs, None);
            self.device.destroy_shader_module(fs, None);
        }
        let pipelines = created.map_err(|(_, r)| native("vkCreateGraphicsPipelines")(r))?;
        self.registry.borrow_mut().pipelines.insert(
            pipeline.id(),
            PipelineEntry {
                pipeline: pipelines[0],
                layout,
            },
        );
        Ok(())
    }

    /// The descriptor set layout for `layout`. Layouts with the same bindings share one native
    /// layout, so per-command bind groups do not create a layout each.
    fn set_layout_for(
        &self,
        layout: &BindGroupLayout,
    ) -> Result<vk::DescriptorSetLayout, GpuError> {
        let key: Vec<(u32, i32)> = layout
            .entries()
            .iter()
            .map(|e| (e.binding, descriptor_type(e.ty).as_raw()))
            .collect();
        if let Some(&cached) = self.registry.borrow().set_layouts.get(&key) {
            return Ok(cached);
        }
        let bindings: Vec<vk::DescriptorSetLayoutBinding> = layout
            .entries()
            .iter()
            .map(|e| {
                vk::DescriptorSetLayoutBinding::default()
                    .binding(e.binding)
                    .descriptor_type(descriptor_type(e.ty))
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::ALL_GRAPHICS)
            })
            .collect();
        let info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
        // SAFETY: the bindings slice lives across the call.
        // The caller owns the layout and records it in the registry, so it is
        // destroyed exactly once, when the device drops.
        let set_layout = unsafe { self.device.create_descriptor_set_layout(&info, None) }
            .map_err(native("vkCreateDescriptorSetLayout"))?;
        self.registry
            .borrow_mut()
            .set_layouts
            .insert(key, set_layout);
        Ok(set_layout)
    }

    /// Registers a bind group against its layout: allocates a descriptor set and
    /// writes every resource into it.
    ///
    /// # Errors
    /// Fails if a referenced buffer or texture is not registered, or if a view
    /// is a sub-range of its texture (not supported yet).
    pub fn register_bind_group(
        &self,
        group: &BindGroup<'_>,
        layout: &BindGroupLayout,
    ) -> Result<(), GpuError> {
        if self.registry.borrow().bind_groups.contains_key(&group.id()) {
            return Ok(());
        }
        let set_layout = self.set_layout_for(layout)?;
        let alloc = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(self.descriptor_pool)
            .set_layouts(std::slice::from_ref(&set_layout));
        // SAFETY: the pool and layout belong to this device.
        let set = unsafe { self.device.allocate_descriptor_sets(&alloc) }
            .map_err(native("vkAllocateDescriptorSets"))?[0];

        enum Info {
            Buffer(vk::DescriptorBufferInfo),
            Image(vk::DescriptorImageInfo),
        }
        let reg = self.registry.borrow();
        let mut writes = Vec::new();
        let mut infos = Vec::new();
        for (binding, resource) in group.resources() {
            let (ty, info) = match resource {
                BindingResource::UniformBuffer(allocation) => {
                    let buffer = *reg
                        .buffers
                        .get(&(allocation.offset(), allocation.size()))
                        .ok_or(GpuError::NotRegistered {
                            kind: "uniform buffer",
                        })?;
                    (
                        vk::DescriptorType::UNIFORM_BUFFER,
                        Info::Buffer(vk::DescriptorBufferInfo {
                            buffer,
                            offset: 0,
                            range: allocation.size(),
                        }),
                    )
                }
                BindingResource::SampledTexture(view) => {
                    let texture = view.texture();
                    let entry = reg
                        .images
                        .get(&(texture.allocation().offset(), texture.allocation().size()))
                        .ok_or(GpuError::NotRegistered { kind: "texture" })?;
                    if view.range() != full_range(&texture.desc()) {
                        return Err(GpuError::Unsupported("image views of a sub-range"));
                    }
                    (
                        vk::DescriptorType::SAMPLED_IMAGE,
                        Info::Image(vk::DescriptorImageInfo {
                            sampler: vk::Sampler::null(),
                            image_view: entry.view,
                            image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                        }),
                    )
                }
                BindingResource::Sampler(_) => (
                    vk::DescriptorType::SAMPLER,
                    Info::Image(vk::DescriptorImageInfo {
                        sampler: self.sampler,
                        image_view: vk::ImageView::null(),
                        image_layout: vk::ImageLayout::UNDEFINED,
                    }),
                ),
            };
            infos.push((*binding, ty, info));
        }
        for (binding, ty, info) in &infos {
            let write = vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(*binding)
                .descriptor_type(*ty);
            writes.push(match info {
                Info::Buffer(b) => write.buffer_info(std::slice::from_ref(b)),
                Info::Image(i) => write.image_info(std::slice::from_ref(i)),
            });
        }
        // SAFETY: every info referenced by a write lives in `infos` until the call returns.
        unsafe { self.device.update_descriptor_sets(&writes, &[]) };
        drop(reg);
        let mut reg = self.registry.borrow_mut();
        reg.bind_groups.insert(group.id(), set);
        Ok(())
    }

    /// Forgets every bind group and returns their descriptor sets to the pool. The device is
    /// idle when this returns. Bind groups must be registered again before a command uses them.
    ///
    /// # Errors
    /// Fails if the device cannot be waited on or the pool cannot be reset.
    pub fn reset_bindings(&self) -> Result<(), GpuError> {
        // SAFETY: the device and pool belong to this device; waiting makes the reset safe.
        unsafe {
            self.device
                .device_wait_idle()
                .map_err(native("vkDeviceWaitIdle"))?;
            self.device
                .reset_descriptor_pool(self.descriptor_pool, vk::DescriptorPoolResetFlags::empty())
                .map_err(native("vkResetDescriptorPool"))?;
        }
        self.registry.borrow_mut().bind_groups.clear();
        Ok(())
    }

    /// Destroys the native image of a registered texture and forgets it. Framebuffers that
    /// use the texture are destroyed too, and every bind group is forgotten, because their
    /// ids are content hashes that a reused allocation could match. Call [`Texture::free`]
    /// afterwards to release its memory.
    ///
    /// # Errors
    /// Fails if the device cannot be waited on or the bindings cannot be reset.
    pub fn release_texture(&self, texture: &Texture) -> Result<(), GpuError> {
        let key = (texture.allocation().offset(), texture.allocation().size());
        // SAFETY: waiting makes every recorded use of the image finished before it is destroyed.
        unsafe { self.device.device_wait_idle() }.map_err(native("vkDeviceWaitIdle"))?;
        {
            let mut reg = self.registry.borrow_mut();
            let stale: Vec<u64> = reg
                .framebuffers
                .iter()
                .filter(|(_, fb)| fb.attachments.iter().any(|(k, _)| *k == key))
                .map(|(id, _)| *id)
                .collect();
            for id in stale {
                if let Some(fb) = reg.framebuffers.remove(&id) {
                    // SAFETY: the device is idle and the framebuffer was created here.
                    unsafe { self.device.destroy_framebuffer(fb.framebuffer, None) };
                }
            }
            if let Some(image) = reg.images.remove(&key) {
                // SAFETY: the device is idle; the view and image were created here.
                unsafe {
                    self.device.destroy_image_view(image.view, None);
                    self.device.destroy_image(image.image, None);
                }
            }
        }
        self.reset_bindings()
    }

    /// Destroys the native buffer of a registered buffer and forgets it, and forgets every
    /// bind group (see [`Device::release_texture`]). Call [`StorageBuffer::free`] afterwards.
    ///
    /// # Errors
    /// Fails if the device cannot be waited on or the bindings cannot be reset.
    pub fn release_buffer(&self, buffer: &StorageBuffer) -> Result<(), GpuError> {
        let key = (buffer.allocation().offset(), buffer.allocation().size());
        // SAFETY: waiting makes every recorded use of the buffer finished before it is destroyed.
        unsafe { self.device.device_wait_idle() }.map_err(native("vkDeviceWaitIdle"))?;
        let removed = self.registry.borrow_mut().buffers.remove(&key);
        if let Some(vk_buffer) = removed {
            // SAFETY: the device is idle; the buffer was created and bound by this device.
            unsafe { self.device.destroy_buffer(vk_buffer, None) };
        }
        self.reset_bindings()
    }

    /// Native image and view for a registered texture, for presentation tests and tooling.
    pub fn texture_view(&self, texture: &Texture) -> Option<vk::ImageView> {
        self.registry
            .borrow()
            .images
            .get(&(texture.allocation().offset(), texture.allocation().size()))
            .map(|e| e.view)
    }

    /// The Vulkan instance, for tools that need the loader handles.
    pub fn instance_handle(&self) -> vk::Instance {
        self.instance.handle()
    }

    /// Name of the physical device, for diagnostics.
    pub fn adapter_name(&self) -> String {
        // SAFETY: `physical` belongs to this instance.
        let props = unsafe { self.instance.get_physical_device_properties(self.physical) };
        // SAFETY: the driver guarantees a NUL-terminated name.
        unsafe { CStr::from_ptr(props.device_name.as_ptr()) }
            .to_string_lossy()
            .into_owned()
    }
}

fn full_range(desc: &tpt_prism_image::TextureDesc) -> tpt_prism_image::SubresourceRange {
    tpt_prism_image::SubresourceRange {
        base_mip: 0,
        mip_count: desc.mip_levels,
        base_layer: 0,
        layer_count: desc.array_layers,
    }
}

fn attachment_description(
    attachment: &AttachmentDesc,
    depth: bool,
    offscreen: bool,
) -> vk::AttachmentDescription {
    let load = match attachment.load_op {
        LoadOp::Clear => vk::AttachmentLoadOp::CLEAR,
        LoadOp::Load => vk::AttachmentLoadOp::LOAD,
        LoadOp::DontCare => vk::AttachmentLoadOp::DONT_CARE,
    };
    let store = match attachment.store_op {
        StoreOp::Store => vk::AttachmentStoreOp::STORE,
        StoreOp::DontCare => vk::AttachmentStoreOp::DONT_CARE,
    };
    let final_layout = match (depth, offscreen) {
        (true, _) => vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
        (false, true) => vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        // Swapchain colour attachments are presented, so they end in the presentation layout.
        (false, false) => vk::ImageLayout::PRESENT_SRC_KHR,
    };
    vk::AttachmentDescription::default()
        .format(vk_format(attachment.format))
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(load)
        .store_op(store)
        .stencil_load_op(if depth {
            load
        } else {
            vk::AttachmentLoadOp::DONT_CARE
        })
        .stencil_store_op(if depth {
            store
        } else {
            vk::AttachmentStoreOp::DONT_CARE
        })
        .initial_layout(if attachment.load_op == LoadOp::Load {
            final_layout
        } else {
            vk::ImageLayout::UNDEFINED
        })
        .final_layout(final_layout)
}

/// Creates one native render pass for `desc`. The offscreen variant ends each attachment
/// in the layout that colour or depth use needs, rather than the presentation layout.
fn create_native_pass(
    device: &AshDevice,
    desc: &RenderPassDesc,
    offscreen: bool,
) -> Result<vk::RenderPass, GpuError> {
    let mut attachments = Vec::new();
    for color in &desc.color_attachments {
        attachments.push(attachment_description(color, false, offscreen));
    }
    if let Some(depth) = &desc.depth_attachment {
        attachments.push(attachment_description(depth, true, offscreen));
    }
    let color_refs: Vec<vk::AttachmentReference> = (0..desc.color_attachments.len())
        .map(|i| vk::AttachmentReference {
            attachment: i as u32,
            layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
        })
        .collect();
    let depth_ref = vk::AttachmentReference {
        attachment: desc.color_attachments.len() as u32,
        layout: vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL,
    };
    let mut subpass = vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&color_refs);
    if desc.depth_attachment.is_some() {
        subpass = subpass.depth_stencil_attachment(&depth_ref);
    }
    // Wait for the presentation engine (or earlier passes) before writing the attachments.
    let dependency = vk::SubpassDependency {
        src_subpass: vk::SUBPASS_EXTERNAL,
        dst_subpass: 0,
        src_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
            | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS,
        dst_stage_mask: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
            | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS,
        dst_access_mask: vk::AccessFlags::COLOR_ATTACHMENT_WRITE
            | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE,
        ..Default::default()
    };
    let info = vk::RenderPassCreateInfo::default()
        .attachments(&attachments)
        .subpasses(std::slice::from_ref(&subpass))
        .dependencies(std::slice::from_ref(&dependency));
    // SAFETY: all referenced slices outlive the call.
    unsafe { device.create_render_pass(&info, None) }.map_err(native("vkCreateRenderPass"))
}

/// The Vulkan colour write flags for a pipeline's channel mask.
fn color_write_mask(mask: ColorWriteMask) -> vk::ColorComponentFlags {
    let mut flags = vk::ColorComponentFlags::empty();
    for (bit, flag) in [
        (0b0001, vk::ColorComponentFlags::R),
        (0b0010, vk::ColorComponentFlags::G),
        (0b0100, vk::ColorComponentFlags::B),
        (0b1000, vk::ColorComponentFlags::A),
    ] {
        if mask.bits & bit != 0 {
            flags |= flag;
        }
    }
    flags
}

fn surface_to_gpu(err: tpt_prism_surface::SurfaceError) -> GpuError {
    match err {
        tpt_prism_surface::SurfaceError::Backend(msg) => GpuError::Binding(msg),
        _ => GpuError::Binding("command recording failed"),
    }
}

fn shader_module(
    device: &AshDevice,
    spirv: &[u8],
    what: &'static str,
) -> Result<vk::ShaderModule, GpuError> {
    if spirv.is_empty() {
        return Err(GpuError::Unsupported(what));
    }
    let words = ash::util::read_spv(&mut std::io::Cursor::new(spirv))
        .map_err(|_| GpuError::Binding("shader bytes are not valid SPIR-V"))?;
    let info = vk::ShaderModuleCreateInfo::default().code(&words);
    // SAFETY: `words` is valid SPIR-V and lives across the call.
    unsafe { device.create_shader_module(&info, None) }.map_err(native("vkCreateShaderModule"))
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: the device is idle before anything is destroyed, and every handle
        // below was created by this device and is destroyed exactly once.
        unsafe {
            let _ = self.device.device_wait_idle();
            let reg = self.registry.get_mut();
            for (_, rp) in reg.render_passes.drain() {
                self.device.destroy_render_pass(rp.render_pass, None);
                self.device.destroy_render_pass(rp.offscreen, None);
            }
            for (_, p) in reg.pipelines.drain() {
                self.device.destroy_pipeline(p.pipeline, None);
                self.device.destroy_pipeline_layout(p.layout, None);
            }
            // Framebuffers reference image views, so they go first.
            for (_, fb) in reg.framebuffers.drain() {
                self.device.destroy_framebuffer(fb.framebuffer, None);
            }
            for (_, image) in reg.images.drain() {
                self.device.destroy_image_view(image.view, None);
                self.device.destroy_image(image.image, None);
            }
            for (_, buffer) in reg.buffers.drain() {
                self.device.destroy_buffer(buffer, None);
            }
            for (_, layout) in reg.set_layouts.drain() {
                self.device.destroy_descriptor_set_layout(layout, None);
            }
            self.device.destroy_sampler(self.sampler, None);
            self.device
                .destroy_descriptor_pool(self.descriptor_pool, None);
            self.device.destroy_command_pool(self.command_pool, None);
            self.device.unmap_memory(self.memory.memory);
            self.device.free_memory(self.memory.memory, None);
            self.device.free_memory(self.image_memory.memory, None);
            self.device.destroy_device(None);
            if self.surface != vk::SurfaceKHR::null() {
                self.surface_loader.destroy_surface(self.surface, None);
            }
            self.instance.destroy_instance(None);
        }
    }
}
