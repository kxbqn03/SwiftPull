use core_model::{AppResult, PostQueueAction, SwiftPullError};
use std::path::Path;
use std::process::Command;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x08000000;

/// Prevents Windows from entering automatic sleep while active downloads are running.
pub fn set_sleep_prevention(prevent: bool) {
    #[cfg(target_os = "windows")]
    {
        const ES_CONTINUOUS: u32 = 0x8000_0000;
        const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
        unsafe extern "system" {
            fn SetThreadExecutionState(esFlags: u32) -> u32;
        }
        let flags = if prevent {
            ES_CONTINUOUS | ES_SYSTEM_REQUIRED
        } else {
            ES_CONTINUOUS
        };
        unsafe {
            let _ = SetThreadExecutionState(flags);
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = prevent;
    }
}

/// Detects whether a full-screen Direct3D game or presentation is currently active.
pub fn is_fullscreen_game_active() -> bool {
    #[cfg(target_os = "windows")]
    {
        unsafe extern "system" {
            fn SHQueryUserNotificationState(pquns: *mut i32) -> i32;
        }
        let mut state: i32 = 0;
        let hr = unsafe { SHQueryUserNotificationState(&mut state) };
        if hr == 0 {
            // 2 = QUNS_BUSY, 3 = QUNS_RUNNING_D3D_FULL_SCREEN, 4 = QUNS_PRESENTATION_MODE
            return matches!(state, 2 | 3 | 4);
        }
    }
    false
}

/// Configures or removes Windows startup registration under HKCU Run.
pub fn set_windows_autolaunch(enabled: bool) -> AppResult<()> {
    #[cfg(target_os = "windows")]
    {
        use winreg::RegKey;
        use winreg::enums::{HKEY_CURRENT_USER, KEY_SET_VALUE};
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = hkcu
            .open_subkey_with_flags(
                "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
                KEY_SET_VALUE,
            )
            .map_err(|e| SwiftPullError::Io(e.to_string()))?;
        if enabled {
            let exe = std::env::current_exe().map_err(|e| SwiftPullError::Io(e.to_string()))?;
            let val = format!("\"{}\" --autostart", exe.to_string_lossy());
            key.set_value("SwiftPull", &val)
                .map_err(|e| SwiftPullError::Io(e.to_string()))?;
        } else {
            let _ = key.delete_value("SwiftPull");
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = enabled;
    }
    Ok(())
}

/// Displays a lightweight non-blocking Windows toast notification.
pub fn show_windows_toast(title: &str, body: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let safe_title = title.replace('\'', "''").replace('\n', " ");
        let safe_body = body.replace('\'', "''").replace('\n', " ");
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             $n = New-Object System.Windows.Forms.NotifyIcon; \
             $n.Icon = [System.Drawing.SystemIcons]::Information; \
             $n.BalloonTipTitle = '{safe_title}'; \
             $n.BalloonTipText = '{safe_body}'; \
             $n.Visible = $true; \
             $n.ShowBalloonTip(4000); \
             Start-Sleep -Milliseconds 4200; \
             $n.Dispose()"
        );
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, body);
    }
}

pub fn execute_post_queue_action(action: PostQueueAction, folder: &Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        match action {
            PostQueueAction::None => {}
            PostQueueAction::NotifyOnly => {
                show_windows_toast("SwiftPull 全部下载已完成", "队列中的全部下载任务已完成");
            }
            PostQueueAction::OpenFolder => {
                show_windows_toast("SwiftPull 全部下载已完成", "正在打开下载目录...");
                let _ = Command::new("explorer").arg(folder).spawn();
            }
            PostQueueAction::SleepPc => {
                show_windows_toast("SwiftPull 全部下载已完成", "系统即将进入休眠...");
                let _ = Command::new("rundll32.exe")
                    .args(["powrprof.dll,SetSuspendState", "0,1,0"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn();
            }
            PostQueueAction::ShutdownPc => {
                show_windows_toast(
                    "SwiftPull 全部下载已完成",
                    "电脑将在 60 秒后自动关机（可运行 shutdown /a 取消）",
                );
                let _ = Command::new("shutdown")
                    .args([
                        "/s",
                        "/t",
                        "60",
                        "/c",
                        "SwiftPull 全部下载已完成，60 秒后自动关机",
                    ])
                    .creation_flags(CREATE_NO_WINDOW)
                    .spawn();
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (action, folder);
    }
}

pub fn run_post_download_cmd(cmd_template: &str, file_path: &Path) {
    let trimmed = cmd_template.trim();
    if trimmed.is_empty() {
        return;
    }
    let resolved = trimmed.replace("{file}", &file_path.to_string_lossy());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("cmd")
            .args(["/C", &resolved])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = resolved;
    }
}

/// Returns the host's primary LAN IPv4 address for Mobile Remote Drop QR codes.
pub fn detect_lan_ipv4() -> Option<String> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    if ip.is_ipv4() && !ip.is_loopback() {
        Some(ip.to_string())
    } else {
        None
    }
}

/// Checks if general TCP internet/gateway connectivity is reachable.
pub fn is_network_likely_online() -> bool {
    let probes = ["223.5.5.5:53", "119.29.29.29:53", "1.1.1.1:53"];
    for addr in probes {
        if let Ok(sock_addr) = addr.parse() {
            if std::net::TcpStream::connect_timeout(
                &sock_addr,
                std::time::Duration::from_millis(600),
            )
            .is_ok()
            {
                return true;
            }
        }
    }
    false
}
