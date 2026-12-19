//! The notification icon has its own Win32 message pump. No GPUI pointers or
//! Rust callbacks are passed through the window procedure.
use super::*;
use std::{
    ptr::{null, null_mut},
    sync::atomic::{AtomicPtr, AtomicU32, Ordering},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::*, WindowsAndMessaging::*},
};

const TRAY: u32 = WM_APP + 1;
const CLICK: u32 = WM_APP + 2;
const RECOVER: u32 = WM_APP + 3;
static HOST: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(null_mut());
static TASKBAR: AtomicU32 = AtomicU32::new(0);

pub(super) fn shutdown() {
    let window = HOST.load(Ordering::Acquire);
    if !window.is_null() {
        // SAFETY: Posting a message to the host does not access its memory.
        unsafe {
            PostMessageW(window, WM_CLOSE, 0, 0);
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Win32 supplies the window handle. Forward callbacks to the owning
    // message loop to avoid borrowing the menu during a nested popup loop.
    unsafe {
        if message == TRAY {
            PostMessageW(window, CLICK, 0, l);
        } else if message == WM_CLOSE {
            PostQuitMessage(0);
        } else if message != 0 && message == TASKBAR.load(Ordering::Relaxed) {
            PostMessageW(window, RECOVER, 0, 0);
        } else {
            return DefWindowProcW(window, message, w, l);
        }
    }
    0
}

fn popup(window: HWND, entries: &[Entry]) -> Option<Action> {
    // SAFETY: The owning thread keeps the menu alive until TrackPopupMenu
    // returns. AppendMenuW copies each terminated label before returning.
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }

        for (i, entry) in entries.iter().enumerate() {
            let label = wide(&entry.label.replace('&', "&&"));
            let flags = if entry.enabled {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            };

            AppendMenuW(menu, flags, i + 1, label.as_ptr());
        }

        let mut cursor = POINT::default();
        GetCursorPos(&mut cursor);
        SetForegroundWindow(window);
        let choice = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
            cursor.x,
            cursor.y,
            0,
            window,
            null(),
        );
        PostMessageW(window, WM_NULL, 0, 0);
        DestroyMenu(menu);
        let index = usize::try_from(choice).ok()?.checked_sub(1)?;

        entries.get(index).filter(|e| e.enabled).map(|e| e.action)
    }
}

pub(super) fn run(mut menu: Menu, updates: Receiver<Menu>, actions: Sender<Action>) {
    let class = wide("BambooLauncher.Tray");
    let title = wide("Bamboo Launcher");
    let taskbar = wide("TaskbarCreated");
    let mut pixels = icon::argb(32);

    for px in pixels.chunks_exact_mut(4) {
        px.reverse();
    } // ARGB to BGRA

    // SAFETY: All Win32 objects below are created, used and released on this
    // thread. CreateIcon reads a 32x32 1-bit mask and a 32-bit pixel buffer.
    unsafe {
        let instance = GetModuleHandleW(null());
        let definition = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: class.as_ptr(),
            hInstance: instance,
            ..Default::default()
        };

        if RegisterClassW(&definition) == 0 {
            return;
        }

        TASKBAR.store(RegisterWindowMessageW(taskbar.as_ptr()), Ordering::Relaxed);
        let host = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );

        if host.is_null() {
            UnregisterClassW(class.as_ptr(), instance);
            return;
        }

        let icon = CreateIcon(
            instance,
            32,
            32,
            1,
            32,
            [0u8; 128].as_ptr(),
            pixels.as_ptr(),
        );
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: host,
            uID: 1,
            uCallbackMessage: TRAY,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            hIcon: icon,
            ..Default::default()
        };
        data.szTip[..title.len()].copy_from_slice(&title);
        HOST.store(host, Ordering::Release);

        if !icon.is_null() && !updates.is_closed() {
            Shell_NotifyIconW(NIM_ADD, &data);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                match msg.message {
                    RECOVER => {
                        Shell_NotifyIconW(NIM_ADD, &data);
                    }
                    CLICK => {
                        if let Ok(next) = updates.try_recv() {
                            menu = next;
                        }

                        let action = match msg.lParam as u32 {
                            WM_LBUTTONUP => Some(Action::Show),
                            WM_RBUTTONUP | WM_CONTEXTMENU => popup(host, &menu),
                            _ => None,
                        };

                        if let Some(action) = action {
                            let _ = actions.try_send(action);
                        }
                    }
                    _ => {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }

            Shell_NotifyIconW(NIM_DELETE, &data);
        }

        HOST.store(null_mut(), Ordering::Release);

        if !icon.is_null() {
            DestroyIcon(icon);
        }

        DestroyWindow(host);
        UnregisterClassW(class.as_ptr(), instance);
    }
}
