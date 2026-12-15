# Changelog

All notable changes to this crate are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The workspace changelog
is at [CHANGELOG.md](https://github.com/tpt-solutions/tpt-prism/blob/master/CHANGELOG.md).

## [Unreleased]

### Added

- `WindowHandle` for Win32, X11, Wayland and AppKit.
- `WindowHandle::from_raw` and `Surface::from_window` for `raw-window-handle` 0.6 types (MIT OR Apache-2.0 OR Zlib).
- `Swapchain`, `SwapchainBackend` and the `Acquired -> Rendered -> Presented` frame type-state.
- `PresentMode` with `VSync`, `Immediate` and `Mailbox`.
- `HeadlessBackend` for tests without a GPU.

### Changed

- Image indices returned by a backend are checked against the image count.

### Fixed

- X11 window id conversion is portable across targets (`c_ulong` width differs).
