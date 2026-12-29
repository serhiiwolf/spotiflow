//! System tray integration and single-instance guard.
//!
//! Currently implemented for Windows only (`Win32` Shell tray icon and named mutex).
//! On non-Windows platforms this module provides safe no-op stubs.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Quit,
}

#[cfg(target_os = "windows")]
mod imp {
    use super::TrayCommand;
    use crate::bridge::CoreBridge;
    use crate::models::UiCommand;
    use gpui::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::{Mutex, OnceLock};
    use tracing::{info, warn};
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, LRESULT, POINT,
        WPARAM,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NOTIFYICONDATAW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
        DispatchMessageW, FindWindowW, GetCursorPos, GetMessageW, LoadIconW, LoadImageW,
        PostMessageW, PostQuitMessage, RegisterClassW, SetForegroundWindow, SetMenuDefaultItem,
        ShowWindow, TrackPopupMenu, TranslateMessage, HICON, IDI_APPLICATION, IMAGE_ICON,
        LR_DEFAULTSIZE, LR_SHARED, MF_SEPARATOR, MF_STRING, MSG, SW_HIDE, SW_RESTORE, SW_SHOW,
        TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY,
        WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP, WNDCLASSW,
    };

    const SINGLE_INSTANCE_MUTEX: &str = "Local\\Spotiflow_SingleInstance_Mutex_v1";
    const TRAY_CLASS_NAME: &str = "SpotiflowTrayHelperClass";
    const TRAY_WINDOW_TITLE: &str = "SpotiflowTrayHelper";
    const TRAY_ICON_UID: u32 = 1;

    const WM_TRAY_CALLBACK: u32 = WM_APP + 1;
    const WM_SPOTIFLOW_SHOW: u32 = WM_APP + 2;

    const IDM_SHOW: usize = 1001;
    const IDM_PLAY_PAUSE: usize = 1002;
    const IDM_NEXT: usize = 1003;
    const IDM_PREV: usize = 1004;
    const IDM_QUIT: usize = 1005;

    struct TraySharedState {
        main_hwnd: AtomicIsize,
        bridge: Mutex<CoreBridge>,
        tray_tx: Mutex<async_channel::Sender<TrayCommand>>,
    }

    static TRAY_STATE: OnceLock<TraySharedState> = OnceLock::new();

    fn wide_null(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(Some(0)).collect()
    }

    fn copy_wide_tip(dst: &mut [u16; 128], text: &str) {
        dst.fill(0);
        for (slot, ch) in dst.iter_mut().take(127).zip(text.encode_utf16()) {
            *slot = ch;
        }
    }

    pub struct SingleInstanceGuard {
        handle: HANDLE,
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }

    /// Acquires the Windows named mutex for single-instance enforcement.
    /// If another Spotiflow instance is already running, focuses/restores its window and returns `None`.
    pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
        let name = wide_null(SINGLE_INSTANCE_MUTEX);
        let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Some(SingleInstanceGuard { handle: null_mut() });
        }
        let err = unsafe { GetLastError() };
        if err == ERROR_ALREADY_EXISTS {
            unsafe {
                CloseHandle(handle);
            }
            focus_existing_instance();
            return None;
        }
        Some(SingleInstanceGuard { handle })
    }

    fn focus_existing_instance() {
        unsafe {
            // First try notifying our tray helper window (works even if main window is hidden in tray)
            let cls = wide_null(TRAY_CLASS_NAME);
            let title = wide_null(TRAY_WINDOW_TITLE);
            let tray_hwnd = FindWindowW(cls.as_ptr(), title.as_ptr());
            if !tray_hwnd.is_null() {
                PostMessageW(tray_hwnd, WM_SPOTIFLOW_SHOW, 0, 0);
                return;
            }
            // Fallback: find the visible Spotiflow window directly by title
            let main_title = wide_null("Spotiflow");
            let main_hwnd = FindWindowW(null(), main_title.as_ptr());
            if !main_hwnd.is_null() {
                ShowWindow(main_hwnd, SW_SHOW);
                ShowWindow(main_hwnd, SW_RESTORE);
                SetForegroundWindow(main_hwnd);
            }
        }
    }

    pub fn extract_hwnd(window: &Window) -> Option<isize> {
        match HasWindowHandle::window_handle(window) {
            Ok(handle) => match handle.as_raw() {
                RawWindowHandle::Win32(win32) => Some(win32.hwnd.get()),
                _ => None,
            },
            Err(_) => None,
        }
    }

    pub fn hide_window_to_tray(hwnd_raw: isize) {
        if hwnd_raw != 0 {
            unsafe {
                ShowWindow(hwnd_raw as HWND, SW_HIDE);
            }
        }
    }

    pub fn show_window_from_tray(hwnd_raw: isize) {
        if hwnd_raw != 0 {
            unsafe {
                let hwnd = hwnd_raw as HWND;
                ShowWindow(hwnd, SW_SHOW);
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
    }

    fn load_app_icon() -> HICON {
        unsafe {
            let hinst = GetModuleHandleW(null());
            // winres embeds the app icon with resource ID 1
            let icon = LoadImageW(
                hinst,
                std::ptr::without_provenance::<u16>(1),
                IMAGE_ICON,
                0,
                0,
                LR_DEFAULTSIZE | LR_SHARED,
            ) as HICON;
            if !icon.is_null() {
                icon
            } else {
                LoadIconW(null_mut(), IDI_APPLICATION)
            }
        }
    }

    unsafe fn show_tray_context_menu(tray_hwnd: HWND) {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let show_lbl = wide_null("Show Spotiflow");
        let pp_lbl = wide_null("Play / Pause");
        let next_lbl = wide_null("Next Track");
        let prev_lbl = wide_null("Previous Track");
        let quit_lbl = wide_null("Quit");

        AppendMenuW(menu, MF_STRING, IDM_SHOW, show_lbl.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, IDM_PLAY_PAUSE, pp_lbl.as_ptr());
        AppendMenuW(menu, MF_STRING, IDM_NEXT, next_lbl.as_ptr());
        AppendMenuW(menu, MF_STRING, IDM_PREV, prev_lbl.as_ptr());
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, IDM_QUIT, quit_lbl.as_ptr());
        SetMenuDefaultItem(menu, IDM_SHOW as u32, 0);

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(tray_hwnd);
        TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            tray_hwnd,
            null(),
        );
        DestroyMenu(menu);
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_TRAY_CALLBACK => {
                let mouse_msg = (lparam & 0xFFFF) as u32;
                match mouse_msg {
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                        if let Some(st) = TRAY_STATE.get() {
                            show_window_from_tray(st.main_hwnd.load(Ordering::Relaxed));
                        }
                    }
                    WM_RBUTTONUP => {
                        show_tray_context_menu(hwnd);
                    }
                    _ => {}
                }
                0
            }
            WM_SPOTIFLOW_SHOW => {
                if let Some(st) = TRAY_STATE.get() {
                    show_window_from_tray(st.main_hwnd.load(Ordering::Relaxed));
                }
                0
            }
            WM_COMMAND => {
                let cmd_id = wparam & 0xFFFF;
                if let Some(st) = TRAY_STATE.get() {
                    match cmd_id {
                        IDM_SHOW => {
                            show_window_from_tray(st.main_hwnd.load(Ordering::Relaxed));
                        }
                        IDM_PLAY_PAUSE => {
                            if let Ok(bridge) = st.bridge.lock() {
                                bridge.send(UiCommand::TogglePlayPause);
                            }
                        }
                        IDM_NEXT => {
                            if let Ok(bridge) = st.bridge.lock() {
                                bridge.send(UiCommand::NextTrack);
                            }
                        }
                        IDM_PREV => {
                            if let Ok(bridge) = st.bridge.lock() {
                                bridge.send(UiCommand::PrevTrack);
                            }
                        }
                        IDM_QUIT => {
                            if let Ok(tx) = st.tray_tx.lock() {
                                let _ = tx.try_send(TrayCommand::Quit);
                            }
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_CLOSE => {
                DestroyWindow(hwnd);
                0
            }
            WM_DESTROY => {
                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = hwnd;
                nid.uID = TRAY_ICON_UID;
                Shell_NotifyIconW(NIM_DELETE, &nid);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub struct SystemTray {
        tray_hwnd: std::sync::Arc<AtomicIsize>,
        closing: std::sync::Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl SystemTray {
        pub fn spawn(
            window: &Window,
            bridge: CoreBridge,
            tray_tx: async_channel::Sender<TrayCommand>,
        ) -> Option<Self> {
            let main_hwnd = extract_hwnd(window)?;
            if let Some(existing) = TRAY_STATE.get() {
                existing.main_hwnd.store(main_hwnd, Ordering::Relaxed);
                if let Ok(mut b) = existing.bridge.lock() {
                    *b = bridge;
                }
                if let Ok(mut tx) = existing.tray_tx.lock() {
                    *tx = tray_tx;
                }
            } else {
                let _ = TRAY_STATE.set(TraySharedState {
                    main_hwnd: AtomicIsize::new(main_hwnd),
                    bridge: Mutex::new(bridge),
                    tray_tx: Mutex::new(tray_tx),
                });
            }

            let tray_hwnd_arc = std::sync::Arc::new(AtomicIsize::new(0));
            let tray_hwnd_thread = tray_hwnd_arc.clone();
            let closing_arc = std::sync::Arc::new(AtomicBool::new(false));
            let closing_thread = closing_arc.clone();

            let handle = std::thread::Builder::new()
                .name("spotiflow-tray".to_string())
                .spawn(move || unsafe {
                    let hinst = GetModuleHandleW(null());
                    let cls = wide_null(TRAY_CLASS_NAME);
                    let title = wide_null(TRAY_WINDOW_TITLE);

                    let wc = WNDCLASSW {
                        style: 0,
                        lpfnWndProc: Some(tray_wnd_proc),
                        cbClsExtra: 0,
                        cbWndExtra: 0,
                        hInstance: hinst,
                        hIcon: null_mut(),
                        hCursor: null_mut(),
                        hbrBackground: null_mut(),
                        lpszMenuName: null(),
                        lpszClassName: cls.as_ptr(),
                    };
                    RegisterClassW(&wc);

                    let hwnd = CreateWindowExW(
                        0,
                        cls.as_ptr(),
                        title.as_ptr(),
                        0,
                        0,
                        0,
                        0,
                        0,
                        null_mut(),
                        null_mut(),
                        hinst,
                        null(),
                    );
                    if hwnd.is_null() {
                        warn!("System tray: failed to create helper HWND");
                        return;
                    }
                    tray_hwnd_thread.store(hwnd as isize, Ordering::Release);

                    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                    nid.hWnd = hwnd;
                    nid.uID = TRAY_ICON_UID;
                    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
                    nid.uCallbackMessage = WM_TRAY_CALLBACK;
                    nid.hIcon = load_app_icon();
                    copy_wide_tip(&mut nid.szTip, "Spotiflow");

                    if Shell_NotifyIconW(NIM_ADD, &nid) == 0 {
                        warn!("System tray: Shell_NotifyIconW(NIM_ADD) failed");
                        tray_hwnd_thread.store(0, Ordering::SeqCst);
                        DestroyWindow(hwnd);
                        return;
                    }
                    if closing_thread.load(Ordering::Acquire) {
                        tray_hwnd_thread.store(0, Ordering::SeqCst);
                        DestroyWindow(hwnd);
                        return;
                    }
                    info!("Windows system tray icon initialized");

                    let mut msg: MSG = std::mem::zeroed();
                    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                        TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                })
                .ok()?;

            Some(Self {
                tray_hwnd: tray_hwnd_arc,
                closing: closing_arc,
                thread: Some(handle),
            })
        }

        pub fn update_tooltip(&self, text: &str) {
            let hwnd_raw = self.tray_hwnd.load(Ordering::Relaxed);
            if hwnd_raw == 0 {
                return;
            }
            unsafe {
                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = hwnd_raw as HWND;
                nid.uID = TRAY_ICON_UID;
                nid.uFlags = NIF_TIP;
                copy_wide_tip(&mut nid.szTip, text);
                Shell_NotifyIconW(NIM_MODIFY, &nid);
            }
        }
    }

    impl Drop for SystemTray {
        fn drop(&mut self) {
            self.closing.store(true, Ordering::Release);
            let hwnd_raw = self.tray_hwnd.swap(0, Ordering::SeqCst);
            if hwnd_raw != 0 {
                let posted = unsafe { PostMessageW(hwnd_raw as HWND, WM_CLOSE, 0, 0) != 0 };
                if posted {
                    if let Some(handle) = self.thread.take() {
                        let _ = handle.join();
                    }
                }
            }
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::TrayCommand;
    use crate::bridge::CoreBridge;
    use gpui::Window;

    pub struct SingleInstanceGuard;

    pub fn acquire_single_instance() -> Option<SingleInstanceGuard> {
        Some(SingleInstanceGuard)
    }

    pub fn extract_hwnd(_window: &Window) -> Option<isize> {
        None
    }

    pub fn hide_window_to_tray(_hwnd_raw: isize) {}

    pub struct SystemTray;

    impl SystemTray {
        pub fn spawn(
            _window: &Window,
            _bridge: CoreBridge,
            _tray_tx: async_channel::Sender<TrayCommand>,
        ) -> Option<Self> {
            None
        }

        pub fn update_tooltip(&self, _text: &str) {}
    }
}

pub use imp::{acquire_single_instance, extract_hwnd, hide_window_to_tray, SystemTray};
