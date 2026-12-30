use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};

static FORCE_QUIT: AtomicBool = AtomicBool::new(false);

pub fn mark_force_quit() {
    FORCE_QUIT.store(true, Ordering::SeqCst);
}

pub fn is_force_quit() -> bool {
    FORCE_QUIT.load(Ordering::SeqCst)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    ShowMain,
    ToggleMiniWidget,
    ResumeAll,
    PauseAll,
    ToggleGameMode,
    Quit,
}

#[cfg(target_os = "windows")]
mod win {
    use super::TrayCommand;
    use std::ffi::c_void;
    use std::sync::mpsc::Sender;
    use std::sync::OnceLock;

    const WM_USER: u32 = 0x0400;
    const WM_TRAYICON: u32 = WM_USER + 42;
    const WM_COMMAND: u32 = 0x0111;
    const WM_DESTROY: u32 = 0x0002;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const NIM_ADD: u32 = 0x00000000;
    const NIM_DELETE: u32 = 0x00000002;
    const NIF_MESSAGE: u32 = 0x00000001;
    const NIF_ICON: u32 = 0x00000002;
    const NIF_TIP: u32 = 0x00000004;
    const MF_STRING: u32 = 0x00000000;
    const MF_SEPARATOR: u32 = 0x00000800;
    const TPM_BOTTOMALIGN: u32 = 0x0020;
    const TPM_LEFTALIGN: u32 = 0x0000;
    const IMAGE_ICON: u32 = 1;
    const LR_DEFAULTSIZE: u32 = 0x0040;
    const SW_HIDE: i32 = 0;
    const SW_RESTORE: i32 = 9;
    const SW_SHOW: i32 = 5;
    const HWND_TOPMOST: isize = -1;
    const HWND_NOTOPMOST: isize = -2;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_SHOWWINDOW: u32 = 0x0040;

    const CMD_SHOW: usize = 1001;
    const CMD_MINI: usize = 1002;
    const CMD_RESUME: usize = 1003;
    const CMD_PAUSE: usize = 1004;
    const CMD_GAME: usize = 1005;
    const CMD_QUIT: usize = 1006;

    static TRAY_TX: OnceLock<Sender<TrayCommand>> = OnceLock::new();

    #[repr(C)]
    struct POINT {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    struct MSG {
        hwnd: isize,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt: POINT,
    }

    #[repr(C)]
    struct WNDCLASSW {
        style: u32,
        lpfn_wnd_proc: unsafe extern "system" fn(isize, u32, usize, isize) -> isize,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: isize,
        h_icon: isize,
        h_cursor: isize,
        hbr_background: isize,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    struct NOTIFYICONDATAW {
        cb_size: u32,
        h_wnd: isize,
        u_id: u32,
        u_flags: u32,
        u_callback_message: u32,
        h_icon: isize,
        sz_tip: [u16; 128],
        dw_state: u32,
        dw_state_mask: u32,
        sz_info: [u16; 256],
        u_timeout_or_version: u32,
        sz_info_title: [u16; 64],
        dw_info_flags: u32,
        guid_item: [u8; 16],
        h_balloon_icon: isize,
    }

    unsafe extern "system" {
        fn GetModuleHandleW(lpModuleName: *const u16) -> isize;
        fn RegisterClassW(lpWndClass: *const WNDCLASSW) -> u16;
        fn CreateWindowExW(
            dwExStyle: u32,
            lpClassName: *const u16,
            lpWindowName: *const u16,
            dwStyle: u32,
            x: i32,
            y: i32,
            nWidth: i32,
            nHeight: i32,
            hWndParent: isize,
            hMenu: isize,
            hInstance: isize,
            lpParam: *mut c_void,
        ) -> isize;
        fn DefWindowProcW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn GetMessageW(lpMsg: *mut MSG, hwnd: isize, min: u32, max: u32) -> i32;
        fn TranslateMessage(lpMsg: *const MSG) -> i32;
        fn DispatchMessageW(lpMsg: *const MSG) -> isize;
        fn PostQuitMessage(exitCode: i32);
        fn SetWindowPos(
            hWnd: isize,
            hWndInsertAfter: isize,
            X: i32,
            Y: i32,
            cx: i32,
            cy: i32,
            uFlags: u32,
        ) -> i32;
        fn LoadImageW(
            hInst: isize,
            name: *const u16,
            imgType: u32,
            cx: i32,
            cy: i32,
            fuLoad: u32,
        ) -> isize;
        fn LoadIconW(hInst: isize, name: *const u16) -> isize;
        fn CreatePopupMenu() -> isize;
        fn AppendMenuW(hMenu: isize, uFlags: u32, uIDNewItem: usize, lpNewItem: *const u16) -> i32;
        fn DestroyMenu(hMenu: isize) -> i32;
        fn TrackPopupMenu(
            hMenu: isize,
            uFlags: u32,
            x: i32,
            y: i32,
            nReserved: i32,
            hWnd: isize,
            prcRect: *const c_void,
        ) -> i32;
        fn GetCursorPos(lpPoint: *mut POINT) -> i32;
        fn SetForegroundWindow(hwnd: isize) -> i32;
        fn FindWindowW(lpClassName: *const u16, lpWindowName: *const u16) -> isize;
        fn ShowWindow(hwnd: isize, nCmdShow: i32) -> i32;
        fn Shell_NotifyIconW(dwMessage: u32, lpData: *mut NOTIFYICONDATAW) -> i32;
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: isize,
        msg: u32,
        wparam: usize,
        lparam: isize,
    ) -> isize {
        match msg {
            WM_TRAYICON => {
                let event = (lparam & 0xffff) as u32;
                if event == WM_LBUTTONDBLCLK {
                    if let Some(tx) = TRAY_TX.get() {
                        let _ = tx.send(TrayCommand::ShowMain);
                    }
                    restore_main_window();
                } else if event == WM_RBUTTONUP {
                    unsafe {
                        let menu = CreatePopupMenu();
                        if menu != 0 {
                            let items: &[(usize, &str)] = &[
                                (CMD_SHOW, "显示 SwiftPull 主窗口"),
                                (CMD_MINI, "切换桌面悬浮网速胶囊"),
                                (0, ""),
                                (CMD_RESUME, "全部开始下载"),
                                (CMD_PAUSE, "全部暂停下载"),
                                (CMD_GAME, "切换游戏限速模式"),
                                (0, ""),
                                (CMD_QUIT, "彻底退出 SwiftPull"),
                            ];
                            for &(id, label) in items {
                                if id == 0 {
                                    AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
                                } else {
                                    let w = to_wide(label);
                                    AppendMenuW(menu, MF_STRING, id, w.as_ptr());
                                }
                            }
                            let mut pt = POINT { x: 0, y: 0 };
                            GetCursorPos(&mut pt);
                            SetForegroundWindow(hwnd);
                            TrackPopupMenu(
                                menu,
                                TPM_BOTTOMALIGN | TPM_LEFTALIGN,
                                pt.x,
                                pt.y,
                                0,
                                hwnd,
                                std::ptr::null(),
                            );
                            DestroyMenu(menu);
                        }
                    }
                }
                0
            }
            WM_COMMAND => {
                let cmd = wparam & 0xffff;
                let mapped = match cmd {
                    CMD_SHOW => {
                        restore_main_window();
                        Some(TrayCommand::ShowMain)
                    }
                    CMD_MINI => Some(TrayCommand::ToggleMiniWidget),
                    CMD_RESUME => Some(TrayCommand::ResumeAll),
                    CMD_PAUSE => Some(TrayCommand::PauseAll),
                    CMD_GAME => Some(TrayCommand::ToggleGameMode),
                    CMD_QUIT => Some(TrayCommand::Quit),
                    _ => None,
                };
                if let (Some(c), Some(tx)) = (mapped, TRAY_TX.get()) {
                    let _ = tx.send(c);
                }
                0
            }
            WM_DESTROY => {
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    pub fn spawn_tray_thread(tx: Sender<TrayCommand>) {
        let _ = TRAY_TX.set(tx);
        std::thread::Builder::new()
            .name("swiftpull-tray".into())
            .spawn(move || unsafe {
                let hinst = GetModuleHandleW(std::ptr::null());
                let cls_name = to_wide("SwiftPullTrayHostClass");
                let wc = WNDCLASSW {
                    style: 0,
                    lpfn_wnd_proc: tray_wnd_proc,
                    cb_cls_extra: 0,
                    cb_wnd_extra: 0,
                    h_instance: hinst,
                    h_icon: 0,
                    h_cursor: 0,
                    hbr_background: 0,
                    lpsz_menu_name: std::ptr::null(),
                    lpsz_class_name: cls_name.as_ptr(),
                };
                RegisterClassW(&wc);
                let hwnd = CreateWindowExW(
                    0,
                    cls_name.as_ptr(),
                    cls_name.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    hinst,
                    std::ptr::null_mut(),
                );
                if hwnd == 0 {
                    return;
                }

                let mut icon = LoadImageW(hinst, 1usize as *const u16, IMAGE_ICON, 16, 16, 0);
                if icon == 0 {
                    icon = LoadIconW(0, 32512usize as *const u16);
                }
                let mut tip = [0u16; 128];
                for (i, ch) in "SwiftPull — Rust 多线程下载器".encode_utf16().take(127).enumerate() {
                    tip[i] = ch;
                }
                let mut nid = NOTIFYICONDATAW {
                    cb_size: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                    h_wnd: hwnd,
                    u_id: 1,
                    u_flags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                    u_callback_message: WM_TRAYICON,
                    h_icon: icon,
                    sz_tip: tip,
                    dw_state: 0,
                    dw_state_mask: 0,
                    sz_info: [0; 256],
                    u_timeout_or_version: 0,
                    sz_info_title: [0; 64],
                    dw_info_flags: 0,
                    guid_item: [0; 16],
                    h_balloon_icon: 0,
                };
                let _ = LR_DEFAULTSIZE;
                Shell_NotifyIconW(NIM_ADD, &mut nid);

                let mut msg = MSG {
                    hwnd: 0,
                    message: 0,
                    w_param: 0,
                    l_param: 0,
                    time: 0,
                    pt: POINT { x: 0, y: 0 },
                };
                while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                Shell_NotifyIconW(NIM_DELETE, &mut nid);
            })
            .ok();
    }

    pub fn restore_main_window() {
        let title = to_wide("SwiftPull — Rust 多线程下载器");
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            if hwnd != 0 {
                ShowWindow(hwnd, SW_SHOW);
                ShowWindow(hwnd, SW_RESTORE);
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
                SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
                SetWindowPos(hwnd, HWND_NOTOPMOST, 0, 0, 0, 0, flags);
                SetForegroundWindow(hwnd);
            }
        }
    }

    pub fn hide_main_window() {
        let title = to_wide("SwiftPull — Rust 多线程下载器");
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            if hwnd != 0 {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub fn pin_mini_window_topmost() {
        let title = to_wide("SwiftPull 极速下载浮窗");
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            if hwnd != 0 {
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
                SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
            }
        }
    }
}

pub fn start_system_tray() -> Receiver<TrayCommand> {
    let (tx, rx) = mpsc::channel();
    #[cfg(target_os = "windows")]
    win::spawn_tray_thread(tx);
    #[cfg(not(target_os = "windows"))]
    let _ = tx;
    rx
}

pub fn restore_main_window() {
    #[cfg(target_os = "windows")]
    win::restore_main_window();
}

pub fn hide_main_window() {
    #[cfg(target_os = "windows")]
    win::hide_main_window();
}

pub fn pin_mini_window_topmost() {
    #[cfg(target_os = "windows")]
    win::pin_mini_window_topmost();
}
