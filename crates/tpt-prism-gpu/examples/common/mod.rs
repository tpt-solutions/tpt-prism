// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Shared Win32 window code for the examples.

#![cfg(windows)]
#![allow(dead_code)]

use tpt_prism_surface::WindowHandle;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, PeekMessageW, RegisterClassW, ShowWindow,
    TranslateMessage, CS_OWNDC, CW_USEDEFAULT, MSG, PM_REMOVE, SW_SHOW, WM_QUIT, WNDCLASSW,
    WS_OVERLAPPEDWINDOW,
};

/// A visible window and its native handles.
pub struct Window {
    pub handle: WindowHandle,
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: forwarding to the default handler with the arguments Windows gave us.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Opens a `width` x `height` window with the given title.
pub fn open(title: &str, width: u32, height: u32) -> Window {
    // SAFETY: plain Win32 window creation with valid, NUL-terminated wide strings.
    unsafe {
        let hinstance = GetModuleHandleW(std::ptr::null());
        let class = wide("tpt-prism-example");
        let wc = WNDCLASSW {
            style: CS_OWNDC,
            lpfnWndProc: Some(window_proc),
            hInstance: hinstance,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        let title = wide(title);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            width as i32,
            height as i32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinstance,
            std::ptr::null(),
        );
        assert!(!hwnd.is_null(), "CreateWindowExW failed");
        ShowWindow(hwnd, SW_SHOW);
        Window {
            handle: WindowHandle::Win32 {
                hwnd: hwnd as usize,
                hinstance: hinstance as usize,
            },
        }
    }
}

/// Dispatches pending messages. Returns `false` once the window asked to quit.
pub fn pump_messages() -> bool {
    let mut running = true;
    let mut msg = MSG::default();
    // SAFETY: `msg` is a valid out-parameter for the calling thread's message queue.
    while unsafe { PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE) } != 0 {
        if msg.message == WM_QUIT {
            running = false;
        }
        // SAFETY: `msg` came from PeekMessageW.
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    running
}

/// Number of frames to run: the first command-line argument, or `default`.
pub fn frame_limit(default: u32) -> u32 {
    std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}
