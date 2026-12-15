# tpt-prism-surface

Window surfaces, swapchains and the frame lifecycle for
[tpt-prism](https://github.com/tpt-solutions/tpt-prism).

Prism never creates windows. The host passes a native handle, and this crate checks it,
then drives a swapchain through a backend.

## What it provides

- **`WindowHandle`**: native handles for Win32 (`HWND` and `HINSTANCE`), X11 (window and
  `Display*`), Wayland (`wl_surface` and `wl_display`) and AppKit (`NSView`).
  `WindowHandle::from_raw` converts `raw-window-handle` 0.6 types, and
  `Surface::from_window` accepts any window that implements them, such as a winit window.
- **`Swapchain`** and **`SwapchainBackend`**: the swapchain owns a backend and validates
  the image indices it returns.
- **Type-state frames**: `Frame<Acquired>` → `submit` → `Frame<Rendered>` → `present` →
  `Frame<Presented>`. A frame borrows its swapchain mutably, so the swapchain cannot be
  recreated while an image is in use.
- **`PresentMode`**: `VSync`, `Immediate` and `Mailbox`.
- **`HeadlessBackend`**: a backend with no GPU, used to test the lifecycle.

Frame pacing and resizing are not automatic (spec 2.5). The host calls `recreate` when it
wants a new size.

## Example

This runs on the headless backend, so it needs no window. A real host passes its own
window handle.

```rust
use tpt_prism_command::CommandEncoder;
use tpt_prism_surface::{
    HeadlessBackend, PresentMode, Surface, Swapchain, SwapchainDesc, WindowHandle,
};

let surface = Surface::new(WindowHandle::Win32 { hwnd: 1, hinstance: 1 }).unwrap();
let desc = SwapchainDesc {
    width: 800,
    height: 600,
    present_mode: PresentMode::VSync,
};
let mut swapchain =
    Swapchain::new(surface, Box::new(HeadlessBackend::new(3)), desc).unwrap();

let commands = CommandEncoder::new().finish();
let frame = swapchain.acquire_next_image().unwrap();
let rendered = frame.submit(&commands).unwrap();
let presented = rendered.present().unwrap();
```

## Platform backends

Backends live in `tpt-prism-gpu`. This crate defines only the handle types and the
lifecycle. Surfaces are implemented on Win32 (Vulkan and DX12), X11 and Wayland (Vulkan,
compile-checked on Linux) and AppKit (Metal, compile-checked on macOS).


## Licence

Dual-licensed under either of

- [MIT licence](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-MIT)
- [Apache licence, version 2.0](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-APACHE)

at your option. Copyright (c) 2026 TPT Solutions.
