// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Platform surfaces and swapchains (spec 3.1).
//!
//! Prism accepts native window handles from the host and never creates
//! windows. The frame lifecycle is encoded as a type-state:
//! `Acquired -> Rendered -> Presented`. A frame borrows its swapchain
//! mutably, so the swapchain cannot be recreated while an image is in use.
//!
//! The platform layer is a [`SwapchainBackend`] trait. The Vulkan, Metal and
//! DX12 implementations are not written yet; [`HeadlessBackend`] lets the
//! lifecycle be tested without a GPU.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::marker::PhantomData;

use raw_window_handle as rwh;

use tpt_prism_command::CommandBuffer;
use tpt_prism_contracts::{Acquired, Presented, Rendered, State};

/// Native window handle supplied by the host. Pointers and handles are passed
/// as integers so this crate needs no FFI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowHandle {
    /// Windows: an `HWND` and its `HINSTANCE`.
    Win32 {
        /// Window handle.
        hwnd: usize,
        /// Module instance handle.
        hinstance: usize,
    },
    /// Linux on X11: a window id and an `Display*`.
    Xlib {
        /// X11 window id.
        window: u64,
        /// X11 `Display` pointer.
        display: usize,
    },
    /// Linux on Wayland: a `wl_surface*` and a `wl_display*`.
    Wayland {
        /// `wl_surface` pointer.
        surface: usize,
        /// `wl_display` pointer.
        display: usize,
    },
    /// macOS: the `NSView` that hosts a `CAMetalLayer`.
    AppKit {
        /// `NSView` pointer.
        ns_view: usize,
    },
}

/// The X11 window id as `u64`. `c_ulong` is 64-bit on some targets and 32-bit on
/// others, so the conversion is an identity on one and a widening on the other.
#[allow(clippy::useless_conversion)]
fn xlib_window(window: std::os::raw::c_ulong) -> u64 {
    u64::from(window)
}

impl WindowHandle {
    /// Converts `raw-window-handle` types, as supplied by a windowing library.
    ///
    /// Windows needs both the `HWND` and the `HINSTANCE`, so a Win32 window
    /// without an instance handle is rejected.
    ///
    /// # Errors
    /// Returns [`SurfaceError::InvalidWindowHandle`] if the window and display
    /// kinds do not match or a required field is missing.
    pub fn from_raw(
        window: rwh::RawWindowHandle,
        display: rwh::RawDisplayHandle,
    ) -> Result<Self, SurfaceError> {
        use rwh::{RawDisplayHandle as D, RawWindowHandle as W};
        let handle = match (window, display) {
            (W::Win32(w), D::Windows(_)) => WindowHandle::Win32 {
                hwnd: w.hwnd.get() as usize,
                hinstance: w.hinstance.ok_or(SurfaceError::InvalidWindowHandle)?.get() as usize,
            },
            (W::Xlib(w), D::Xlib(d)) => WindowHandle::Xlib {
                window: xlib_window(w.window),
                display: d.display.ok_or(SurfaceError::InvalidWindowHandle)?.as_ptr() as usize,
            },
            (W::Wayland(w), D::Wayland(d)) => WindowHandle::Wayland {
                surface: w.surface.as_ptr() as usize,
                display: d.display.as_ptr() as usize,
            },
            (W::AppKit(w), D::AppKit(_)) => WindowHandle::AppKit {
                ns_view: w.ns_view.as_ptr() as usize,
            },
            _ => return Err(SurfaceError::InvalidWindowHandle),
        };
        Ok(handle)
    }
}

/// How queued images are presented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresentMode {
    /// Wait for vertical blank; no tearing.
    VSync,
    /// Present immediately; may tear.
    Immediate,
    /// Replace the queued image with the newest one.
    Mailbox,
}

/// Swapchain configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SwapchainDesc {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Presentation mode.
    pub present_mode: PresentMode,
}

/// Errors from surface and swapchain operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceError {
    /// A handle field is zero or null.
    InvalidWindowHandle,
    /// Width or height is zero.
    ZeroExtent,
    /// The backend reported zero images.
    NoImages,
    /// The backend returned an image index outside the swapchain.
    ImageIndexOutOfRange {
        /// Index returned by the backend.
        index: u32,
        /// Number of images in the swapchain.
        count: u32,
    },
    /// The platform backend failed.
    Backend(&'static str),
}

/// Platform side of a swapchain. Vulkan, Metal and DX12 each implement this.
pub trait SwapchainBackend {
    /// Number of images in the chain.
    fn image_count(&self) -> u32;

    /// Acquires the next image and returns its index.
    fn acquire_next_image(&mut self) -> Result<u32, SurfaceError>;

    /// Executes `commands` into the image at `index`. The backend waits for the
    /// image to be available and signals completion for [`SwapchainBackend::present`].
    fn submit(&mut self, index: u32, commands: &CommandBuffer) -> Result<(), SurfaceError>;

    /// Queues the image at `index` for presentation.
    fn present(&mut self, index: u32) -> Result<(), SurfaceError>;

    /// Rebuilds the chain for a new configuration.
    fn recreate(&mut self, desc: &SwapchainDesc) -> Result<(), SurfaceError>;
}

/// A native window that Prism can render to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Surface {
    handle: WindowHandle,
}

impl Surface {
    /// Wraps a host window handle.
    ///
    /// # Errors
    /// Returns [`SurfaceError::InvalidWindowHandle`] if any field is zero.
    pub fn new(handle: WindowHandle) -> Result<Self, SurfaceError> {
        let valid = match handle {
            WindowHandle::Win32 { hwnd, hinstance } => hwnd != 0 && hinstance != 0,
            WindowHandle::Xlib { window, display } => window != 0 && display != 0,
            WindowHandle::Wayland { surface, display } => surface != 0 && display != 0,
            WindowHandle::AppKit { ns_view } => ns_view != 0,
        };
        if valid {
            Ok(Self { handle })
        } else {
            Err(SurfaceError::InvalidWindowHandle)
        }
    }

    /// Wraps a window from any `raw-window-handle` provider (for example a
    /// `winit` window). Prism copies the handle values and does not keep the
    /// window alive; the host must keep the window open while the surface exists.
    ///
    /// # Errors
    /// Returns [`SurfaceError::InvalidWindowHandle`] if the window has no
    /// handle, the handle kinds do not match, or a field is null.
    pub fn from_window<W>(window: &W) -> Result<Self, SurfaceError>
    where
        W: rwh::HasWindowHandle + rwh::HasDisplayHandle,
    {
        let window_raw = window
            .window_handle()
            .map_err(|_| SurfaceError::InvalidWindowHandle)?
            .as_raw();
        let display_raw = window
            .display_handle()
            .map_err(|_| SurfaceError::InvalidWindowHandle)?
            .as_raw();
        Self::new(WindowHandle::from_raw(window_raw, display_raw)?)
    }

    /// The host window handle.
    pub const fn handle(&self) -> WindowHandle {
        self.handle
    }
}

/// Index of a swapchain image. Only the swapchain creates these, and only
/// after checking the index against the image count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageIndex(u32);

impl ImageIndex {
    /// The raw image index.
    pub const fn get(self) -> u32 {
        self.0
    }
}

/// A swapchain: the images presented to one surface.
pub struct Swapchain {
    #[allow(dead_code)]
    surface: Surface,
    backend: Box<dyn SwapchainBackend>,
    desc: SwapchainDesc,
}

fn validate(desc: &SwapchainDesc) -> Result<(), SurfaceError> {
    if desc.width == 0 || desc.height == 0 {
        Err(SurfaceError::ZeroExtent)
    } else {
        Ok(())
    }
}

impl Swapchain {
    /// Creates a swapchain for `surface` on `backend`.
    pub fn new(
        surface: Surface,
        backend: Box<dyn SwapchainBackend>,
        desc: SwapchainDesc,
    ) -> Result<Self, SurfaceError> {
        validate(&desc)?;
        if backend.image_count() == 0 {
            return Err(SurfaceError::NoImages);
        }
        Ok(Self {
            surface,
            backend,
            desc,
        })
    }

    /// The current configuration.
    pub const fn desc(&self) -> SwapchainDesc {
        self.desc
    }

    /// Rebuilds the chain. Takes `&mut self`, so no frame can be in flight.
    pub fn recreate(&mut self, desc: SwapchainDesc) -> Result<(), SurfaceError> {
        validate(&desc)?;
        self.backend.recreate(&desc)?;
        self.desc = desc;
        Ok(())
    }

    /// Acquires the next image for rendering.
    ///
    /// The index is checked against the image count on every call, in all build
    /// profiles, because the backend is FFI and its output is not trusted.
    pub fn acquire_next_image(&mut self) -> Result<Frame<'_, Acquired>, SurfaceError> {
        let index = self.backend.acquire_next_image()?;
        let count = self.backend.image_count();
        if index >= count {
            return Err(SurfaceError::ImageIndexOutOfRange { index, count });
        }
        Ok(Frame {
            swapchain: self,
            index: ImageIndex(index),
            _state: PhantomData,
        })
    }
}

/// One swapchain image moving through the frame lifecycle.
#[must_use = "an acquired frame must be rendered and presented"]
pub struct Frame<'a, S: State> {
    swapchain: &'a mut Swapchain,
    index: ImageIndex,
    _state: PhantomData<S>,
}

impl<'a, S: State> Frame<'a, S> {
    /// The image this frame refers to.
    pub const fn index(&self) -> ImageIndex {
        self.index
    }

    fn transition<T: State>(self) -> Frame<'a, T> {
        Frame {
            swapchain: self.swapchain,
            index: self.index,
            _state: PhantomData,
        }
    }
}

impl<'a> Frame<'a, Acquired> {
    /// Executes the recorded commands into this image. This is the only way to
    /// reach `Rendered`, so an image cannot be presented without being written.
    ///
    /// # Errors
    /// Returns the backend's error if submission fails.
    pub fn submit(self, commands: &CommandBuffer) -> Result<Frame<'a, Rendered>, SurfaceError> {
        self.swapchain.backend.submit(self.index.0, commands)?;
        Ok(self.transition())
    }
}

impl<'a> Frame<'a, Rendered> {
    /// Queues the image for presentation.
    pub fn present(self) -> Result<Frame<'a, Presented>, SurfaceError> {
        self.swapchain.backend.present(self.index.0)?;
        Ok(self.transition())
    }
}

/// A headless backend that cycles through `image_count` images. It records
/// presented indices and needs no GPU or window.
#[derive(Debug)]
pub struct HeadlessBackend {
    image_count: u32,
    next: u32,
    presented: Vec<u32>,
    submitted: Vec<(u32, usize)>,
}

impl HeadlessBackend {
    /// Creates a backend with `image_count` images.
    pub const fn new(image_count: u32) -> Self {
        Self {
            image_count,
            next: 0,
            presented: Vec::new(),
            submitted: Vec::new(),
        }
    }

    /// Indices passed to [`SwapchainBackend::present`], in order.
    pub fn presented(&self) -> &[u32] {
        &self.presented
    }

    /// `(image index, command count)` for each submission, in order.
    pub fn submitted(&self) -> &[(u32, usize)] {
        &self.submitted
    }
}

impl SwapchainBackend for HeadlessBackend {
    fn image_count(&self) -> u32 {
        self.image_count
    }

    fn acquire_next_image(&mut self) -> Result<u32, SurfaceError> {
        if self.image_count == 0 {
            return Err(SurfaceError::NoImages);
        }
        let index = self.next;
        self.next = (self.next + 1) % self.image_count;
        Ok(index)
    }

    fn submit(&mut self, index: u32, commands: &CommandBuffer) -> Result<(), SurfaceError> {
        self.submitted.push((index, commands.commands().len()));
        Ok(())
    }

    fn present(&mut self, index: u32) -> Result<(), SurfaceError> {
        self.presented.push(index);
        Ok(())
    }

    fn recreate(&mut self, _desc: &SwapchainDesc) -> Result<(), SurfaceError> {
        self.next = 0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_prism_command::CommandEncoder;

    fn desc() -> SwapchainDesc {
        SwapchainDesc {
            width: 640,
            height: 480,
            present_mode: PresentMode::Mailbox,
        }
    }

    fn surface() -> Surface {
        Surface::new(WindowHandle::Win32 {
            hwnd: 1,
            hinstance: 1,
        })
        .unwrap()
    }

    #[test]
    fn converts_raw_win32_handles() {
        use std::num::NonZeroIsize;
        let window =
            rwh::RawWindowHandle::Win32(rwh::Win32WindowHandle::new(NonZeroIsize::new(7).unwrap()));
        let display = rwh::RawDisplayHandle::Windows(rwh::WindowsDisplayHandle::new());
        let mut win = rwh::Win32WindowHandle::new(NonZeroIsize::new(7).unwrap());
        win.hinstance = Some(NonZeroIsize::new(9).unwrap());
        let window_full = rwh::RawWindowHandle::Win32(win);
        assert_eq!(
            WindowHandle::from_raw(window_full, display),
            Ok(WindowHandle::Win32 {
                hwnd: 7,
                hinstance: 9
            })
        );
        // No instance handle: rejected.
        assert_eq!(
            WindowHandle::from_raw(window, display),
            Err(SurfaceError::InvalidWindowHandle)
        );
    }

    #[test]
    fn rejects_mismatched_raw_kinds() {
        let window = rwh::RawWindowHandle::AppKit(rwh::AppKitWindowHandle::new(
            std::ptr::NonNull::dangling(),
        ));
        let display = rwh::RawDisplayHandle::Windows(rwh::WindowsDisplayHandle::new());
        assert_eq!(
            WindowHandle::from_raw(window, display),
            Err(SurfaceError::InvalidWindowHandle)
        );
    }

    #[test]
    fn rejects_null_handles() {
        assert_eq!(
            Surface::new(WindowHandle::AppKit { ns_view: 0 }),
            Err(SurfaceError::InvalidWindowHandle)
        );
        assert_eq!(
            Surface::new(WindowHandle::Xlib {
                window: 7,
                display: 0
            }),
            Err(SurfaceError::InvalidWindowHandle)
        );
    }

    #[test]
    fn rejects_zero_extent_and_empty_chains() {
        let zero = SwapchainDesc { width: 0, ..desc() };
        assert!(matches!(
            Swapchain::new(surface(), Box::new(HeadlessBackend::new(2)), zero),
            Err(SurfaceError::ZeroExtent)
        ));
        assert!(matches!(
            Swapchain::new(surface(), Box::new(HeadlessBackend::new(0)), desc()),
            Err(SurfaceError::NoImages)
        ));
    }

    #[test]
    fn frame_lifecycle_acquire_render_present() {
        let mut chain =
            Swapchain::new(surface(), Box::new(HeadlessBackend::new(2)), desc()).unwrap();

        let frame = chain.acquire_next_image().unwrap();
        assert_eq!(frame.index().get(), 0);
        let rendered = frame.submit(&CommandEncoder::new().finish()).unwrap();
        let presented = rendered.present().unwrap();
        assert_eq!(presented.index().get(), 0);

        let second = chain.acquire_next_image().unwrap();
        assert_eq!(second.index().get(), 1);
    }

    #[test]
    fn indices_stay_within_image_count() {
        let mut chain =
            Swapchain::new(surface(), Box::new(HeadlessBackend::new(3)), desc()).unwrap();
        for _ in 0..10 {
            let frame = chain.acquire_next_image().unwrap();
            assert!(frame.index().get() < 3);
            let _presented = frame
                .submit(&CommandEncoder::new().finish())
                .unwrap()
                .present()
                .unwrap();
        }
    }

    #[test]
    fn backend_index_out_of_range_is_rejected() {
        struct Rogue;
        impl SwapchainBackend for Rogue {
            fn image_count(&self) -> u32 {
                2
            }
            fn acquire_next_image(&mut self) -> Result<u32, SurfaceError> {
                Ok(5)
            }
            fn submit(&mut self, _: u32, _: &CommandBuffer) -> Result<(), SurfaceError> {
                Ok(())
            }
            fn present(&mut self, _: u32) -> Result<(), SurfaceError> {
                Ok(())
            }
            fn recreate(&mut self, _: &SwapchainDesc) -> Result<(), SurfaceError> {
                Ok(())
            }
        }
        let mut chain = Swapchain::new(surface(), Box::new(Rogue), desc()).unwrap();
        assert!(matches!(
            chain.acquire_next_image(),
            Err(SurfaceError::ImageIndexOutOfRange { index: 5, count: 2 })
        ));
    }

    #[test]
    fn recreate_applies_new_configuration() {
        let mut chain =
            Swapchain::new(surface(), Box::new(HeadlessBackend::new(2)), desc()).unwrap();
        let resized = SwapchainDesc {
            width: 1280,
            height: 720,
            present_mode: PresentMode::VSync,
        };
        chain.recreate(resized).unwrap();
        assert_eq!(chain.desc(), resized);
    }
}
