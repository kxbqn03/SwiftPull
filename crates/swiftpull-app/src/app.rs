use crate::mini_widget::MiniWidgetView;
use crate::theme_glass;
use crate::tray_win::TrayCommand;
use crate::views;
use app_service::{AppController, AppSnapshot};
use core_model::{
    AppConfig, BackendKind, BtFileItem, BtPeerInfo, DownloadRequest, GlassMaterial,
    MediaProbeResult, NetdiskEntry, PostQueueAction, ResolvedFile, ShareFileItem, ShareParseResult,
    SiteProxyMode, SiteRule, SniffedResource, SourceOrigin, TaskId, TaskStatus,
    TorrentSearchResult, format_speed, new_task_id,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::InputState;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, Theme, ThemeMode, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use parser::qr_login::{QrPollState, QrProvider, QrSession};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Downloads,
    NewTask,
    Netdisk,
    MediaHub,
    Engines,
    LinkSwift,
    Stats,
    Settings,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Downloads => "下载任务",
            Page::NewTask => "新建与智能解析",
            Page::Netdisk => "网盘解析中心",
            Page::MediaHub => "媒体与嗅探中心",
            Page::Engines => "外部引擎管理",
            Page::LinkSwift => "接入与生态中心",
            Page::Stats => "数据统计仪表盘",
            Page::Settings => "系统设置",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Page::Downloads => "支持 HTTP/HTTPS、HLS m3u8、BT/磁力、HuggingFace、网盘与 Steam 双轨实时遥测",
            Page::NewTask => "支持直链、magnet: 磁力、.torrent 种子、Metalink、FTP/SFTP、thunder://、GitHub 加速与 LinkSwift 命令",
            Page::Netdisk => "支持免登录解析 123云盘 / 夸克 / 天翼 / 蓝奏云 / 百度 分享链接，也可导入自有 Cookie 浏览网盘",
            Page::MediaHub => "内置 yt-dlp 全平台视频音频解析、网页批量资源嗅探、BT 公共搜源与 RSS 自动追更",
            Page::Engines => "统一管理与调度 Aria2 / Motrix / Gopeed / IDM 外部下载器",
            Page::LinkSwift => "内置 Aria2 / Gopeed / LinkSwift IDM / MCP AI 协议、Chrome/Edge 扩展与手机扫码投递",
            Page::Stats => "本地累计流量、峰值速率、分引擎与文件类型占比及自定义计划队列一览",
            Page::Settings => "配置托盘/防休眠/游戏降速/SSD 缓存/100+ Tracker/站点规则/WebDAV 与在线更新",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetBrowser {
    Edge,
    Chrome,
}

impl TargetBrowser {
    pub fn label(self) -> &'static str {
        match self {
            TargetBrowser::Edge => "Edge",
            TargetBrowser::Chrome => "Chrome",
        }
    }

    pub fn extensions_url(self) -> &'static str {
        match self {
            TargetBrowser::Edge => "edge://extensions/",
            TargetBrowser::Chrome => "chrome://extensions/",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    Download,
    Network,
    Automation,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaHubTab {
    Video,
    Sniffer,
    TorrentSearch,
    Rss,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskFilter {
    All,
    Active,
    Queued,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetdiskTab {
    ShareLink,
    Quark,
    Baidu,
    GitHub,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub is_error: bool,
    pub expires_at: Instant,
}

pub struct SwiftPullApp {
    pub controller: Arc<AppController>,
    pub snapshot: AppSnapshot,
    pub active_page: Page,
    pub settings_tab: SettingsTab,
    pub task_filter: TaskFilter,
    pub netdisk_tab: NetdiskTab,
    pub toast: Option<Toast>,
    pub dark_mode: bool,
    pub glass_material: GlassMaterial,
    pub brand_icon: Arc<Image>,
    pub page_anim_seq: u64,
    pub toast_anim_seq: u64,

    // Downloads view inputs & task detail drawer
    pub search_input: Entity<InputState>,
    pub omni_input: Entity<InputState>,
    pub selected_task_id: Option<TaskId>,
    pub detail_replace_url_input: Entity<InputState>,
    pub detail_bt_files: Vec<BtFileItem>,
    pub detail_bt_peers: Vec<BtPeerInfo>,
    pub detail_sha256: Option<String>,
    pub delete_with_files: bool,

    // Media Hub / Sniffer / BT Search / RSS state
    pub media_tab: MediaHubTab,
    pub media_url_input: Entity<InputState>,
    pub media_probe: Option<MediaProbeResult>,
    pub media_thumb_image: Option<Arc<Image>>,
    pub media_loading: bool,
    pub media_embed_subs: bool,
    pub sniff_url_input: Entity<InputState>,
    pub sniffed_items: Vec<SniffedResource>,
    pub sniff_loading: bool,
    pub bt_search_input: Entity<InputState>,
    pub bt_search_results: Vec<TorrentSearchResult>,
    pub bt_search_last_query: String,
    pub bt_search_loading: bool,
    pub rss_url_input: Entity<InputState>,
    pub rss_keyword_input: Entity<InputState>,

    // New Task / Smart Parse view state
    pub url_input: Entity<InputState>,
    pub filename_input: Entity<InputState>,
    pub save_dir_input: Entity<InputState>,
    pub cookie_input: Entity<InputState>,
    pub ua_input: Entity<InputState>,
    pub referer_input: Entity<InputState>,
    pub hash_input: Entity<InputState>,
    pub mirror_urls: Vec<String>,
    pub resolved_size: Option<u64>,
    pub resolved_range: Option<bool>,
    pub resolved_origin: SourceOrigin,
    pub selected_threads: u8,
    pub selected_backend: BackendKind,
    pub manual_backend_selected: bool,
    pub is_resolving: bool,
    pub paste_resolving: bool,

    // Netdisk view state
    pub share_text_input: Entity<InputState>,
    pub share_pwd_input: Entity<InputState>,
    pub share_result: Option<ShareParseResult>,
    pub share_loading: bool,
    pub qr_session: Option<QrSession>,
    pub qr_status_text: String,
    pub qr_loading: bool,
    pub qr_generation: u64,
    pub quark_logged_in: bool,
    pub baidu_logged_in: bool,
    pub quark_cookie_input: Entity<InputState>,
    pub quark_fid_input: Entity<InputState>,
    pub quark_entries: Vec<NetdiskEntry>,
    pub quark_dir_stack: Vec<(String, String)>,
    pub quark_loading: bool,
    pub baidu_cookie_input: Entity<InputState>,
    pub baidu_dir_input: Entity<InputState>,
    pub baidu_entries: Vec<NetdiskEntry>,
    pub baidu_loading: bool,
    pub github_url_input: Entity<InputState>,
    pub netdisk_backend: BackendKind,

    // Engines view inputs
    pub aria2_url_input: Entity<InputState>,
    pub aria2_secret_input: Entity<InputState>,
    pub motrix_url_input: Entity<InputState>,
    pub motrix_secret_input: Entity<InputState>,
    pub gopeed_url_input: Entity<InputState>,
    pub gopeed_token_input: Entity<InputState>,
    pub idm_exe_input: Entity<InputState>,
    pub idm_ef2_dir_input: Entity<InputState>,
    pub idm_prefer_ef2: bool,
    pub engine_busy: Option<BackendKind>,
    pub all_engines_busy: bool,

    // Settings view inputs
    pub cfg_save_dir_input: Entity<InputState>,
    pub cfg_threads_input: Entity<InputState>,
    pub cfg_concurrent_input: Entity<InputState>,
    pub cfg_proxy_input: Entity<InputState>,
    pub cfg_speed_limit_input: Entity<InputState>,
    pub cfg_rpc_host_input: Entity<InputState>,
    pub cfg_rpc_port_input: Entity<InputState>,
    pub cfg_rpc_secret_input: Entity<InputState>,
    pub cfg_github_mirrors_input: Entity<InputState>,
    pub cfg_staging_dir_input: Entity<InputState>,
    pub cfg_game_limit_input: Entity<InputState>,
    pub cfg_webhook_input: Entity<InputState>,
    pub cfg_post_cmd_input: Entity<InputState>,
    pub cfg_bind_iface_input: Entity<InputState>,
    pub cfg_drop_pin_input: Entity<InputState>,
    pub cfg_webdav_url_input: Entity<InputState>,
    pub cfg_webdav_user_input: Entity<InputState>,
    pub cfg_webdav_pass_input: Entity<InputState>,
    pub cfg_rule_domain_input: Entity<InputState>,
    pub cfg_rule_dir_input: Entity<InputState>,
    pub cfg_rpc_enabled: bool,
    pub cfg_auto_update: bool,
    pub cfg_smart_routing: bool,
    pub cfg_auto_categorize: bool,
    pub cfg_auto_failover: bool,
    pub cfg_minimize_to_tray: bool,
    pub cfg_start_minimized: bool,
    pub cfg_popup_mini_on_incoming: bool,
    pub cfg_mini_auto_hide: bool,
    pub cfg_auto_launch: bool,
    pub mini_widget_open: Arc<std::sync::atomic::AtomicBool>,
    pub cfg_prevent_sleep: bool,
    pub cfg_clipboard_monitor: bool,
    pub cfg_auto_game_mode: bool,
    pub cfg_auto_extract: bool,
    pub cfg_delete_archive: bool,
    pub cfg_remote_drop: bool,
    pub cfg_webdav_enabled: bool,
    pub cfg_post_queue_action: PostQueueAction,
    pub tracker_syncing: bool,
    pub last_clipboard_seen: String,

    _subscriptions: Vec<Subscription>,
}

impl SwiftPullApp {
    pub fn new(
        controller: Arc<AppController>,
        tray_rx: Receiver<TrayCommand>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let snapshot = controller.snapshot();
        let cfg = snapshot.config.clone();
        let quark_cookie = controller.load_quark_cookie();
        let baidu_cookie = controller.load_baidu_cookie();
        let quark_logged_in = !quark_cookie.trim().is_empty();
        let baidu_logged_in = !baidu_cookie.trim().is_empty();
        let discovered_idm = engine_adapters::discover_idm_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();

        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索文件名、类型或来源..."));
        let omni_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("粘贴任意链接、magnet: 磁力、.torrent、thunder://、网盘分享或批量多行链接...")
        });
        let url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("输入 HTTP/HTTPS、magnet: 磁力、.torrent 路径、FTP/SFTP、thunder:// 或 LinkSwift 命令")
        });
        let filename_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("留空自动推断文件名"));
        let save_dir_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(cfg.default_save_dir.to_string_lossy().into_owned())
        });
        let cookie_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("可选 Cookie（网盘直链必填）")
        });
        let ua_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("可选 User-Agent")
        });
        let referer_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("可选 Referer（如 https://pan.quark.cn/）")
        });
        let hash_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("可选 SHA-256 hex 或 SHA-512 base64 校验值")
        });

        let share_text_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("粘贴分享链接或整段文字（支持 123云盘 / 夸克 / 天翼 / 蓝奏云 / 百度，自动识别提取码）")
        });
        let share_pwd_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("提取码（可选）")
        });
        let quark_cookie_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("粘贴本人夸克网盘网页端 Cookie（加密保存至系统凭据库）")
                .masked(true)
                .default_value(quark_cookie)
        });
        let quark_fid_input = cx.new(|cx| InputState::new(window, cx).default_value("0"));
        let baidu_cookie_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("粘贴本人百度网盘网页端 Cookie（含 BDUSS/STOKEN，加密保存）")
                .masked(true)
                .default_value(baidu_cookie)
        });
        let baidu_dir_input = cx.new(|cx| InputState::new(window, cx).default_value("/"));
        let github_url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("粘贴 GitHub Releases 下载链接，自动附加多源镜像与 latest.yml 校验")
        });

        let aria2_url_input = cx.new(|cx| InputState::new(window, cx).default_value(cfg.aria2.url.clone()));
        let aria2_secret_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("留空无密钥")
                .masked(true)
                .default_value(cfg.aria2.secret.clone())
        });
        let motrix_url_input = cx.new(|cx| InputState::new(window, cx).default_value(cfg.motrix.url.clone()));
        let motrix_secret_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("留空无密钥")
                .masked(true)
                .default_value(cfg.motrix.secret.clone())
        });
        let gopeed_url_input = cx.new(|cx| InputState::new(window, cx).default_value(cfg.gopeed.base_url.clone()));
        let gopeed_token_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("可选 API Token")
                .masked(true)
                .default_value(cfg.gopeed.token.clone())
        });
        let idm_exe_input = cx.new(|cx| {
            let val = cfg
                .idm
                .exe_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or(discovered_idm);
            InputState::new(window, cx)
                .placeholder("IDMan.exe 路径")
                .default_value(val)
        });
        let idm_ef2_dir_input = cx.new(|cx| {
            let val = cfg
                .idm
                .ef2_export_dir
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            InputState::new(window, cx)
                .placeholder("留空默认导出至下载目录")
                .default_value(val)
        });

        let cfg_save_dir_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(cfg.default_save_dir.to_string_lossy().into_owned())
        });
        let cfg_threads_input =
            cx.new(|cx| InputState::new(window, cx).default_value(cfg.default_threads.to_string()));
        let cfg_concurrent_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(cfg.max_concurrent_tasks.to_string())
        });
        let cfg_proxy_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("例如 http://127.0.0.1:7890 或 socks5://127.0.0.1:7890")
                .default_value(cfg.proxy_url.clone().unwrap_or_default())
        });
        let cfg_speed_limit_input =
            cx.new(|cx| InputState::new(window, cx).default_value(cfg.speed_limit_kbps.to_string()));
        let cfg_rpc_host_input =
            cx.new(|cx| InputState::new(window, cx).default_value(cfg.rpc_host.clone()));
        let cfg_rpc_port_input =
            cx.new(|cx| InputState::new(window, cx).default_value(cfg.rpc_port.to_string()));
        let cfg_rpc_secret_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("留空免密（建议仅绑定 127.0.0.1）")
                .masked(true)
                .default_value(cfg.rpc_secret.clone())
        });
        let cfg_github_mirrors_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(cfg.github_mirrors.join(", "))
        });
        let detail_replace_url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("粘贴新直链，保留本地 .swp 已下进度续传...")
        });
        let media_url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("粘贴 B站 / YouTube / 抖音 / Vimeo 等视频链接...")
        });
        let sniff_url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("粘贴任意网页地址，批量嗅探全部可下载文件与磁力...")
        });
        let bt_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入关键词搜索公共 BT 种子索引（如 Ubuntu 24.04）...")
        });
        let rss_url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("RSS / Atom 订阅链接...")
        });
        let rss_keyword_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("正则关键字过滤（可选）")
        });
        let cfg_staging_dir_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("留空直接写入保存目录")
                .default_value(
                    cfg.staging_dir
                        .as_ref()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                )
        });
        let cfg_game_limit_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(cfg.game_mode_limit_kbps.to_string())
        });
        let cfg_webhook_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("可选 Webhook 通知 URL")
                .default_value(cfg.webhook_url.clone().unwrap_or_default())
        });
        let cfg_post_cmd_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("例如: echo {file}")
                .default_value(cfg.post_download_cmd.clone().unwrap_or_default())
        });
        let cfg_bind_iface_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("例如 192.168.1.100（留空自动）")
                .default_value(cfg.bind_interface.clone().unwrap_or_default())
        });
        let cfg_drop_pin_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(cfg.remote_drop_pin.clone())
        });
        let cfg_webdav_url_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("例如 http://192.168.1.2:5244/dav/Downloads")
                .default_value(cfg.webdav.base_url.clone())
        });
        let cfg_webdav_user_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("WebDAV 用户名")
                .default_value(cfg.webdav.username.clone())
        });
        let cfg_webdav_pass_input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("WebDAV 密码")
                .default_value(cfg.webdav.password.clone())
        });
        let cfg_rule_domain_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("例如 *.quark.cn")
        });
        let cfg_rule_dir_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("可选专属保存目录")
        });

        let search_sub = cx.observe(&search_input, |_, _, cx| cx.notify());

        // Start 250ms polling task on GPUI's executor to sync AppSnapshot, System Tray commands, and Clipboard Monitor.
        let ctrl_poll = controller.clone();
        let initial_wake_seq = snapshot.incoming_wake_seq;
        cx.spawn_in(window, async move |this, cx| {
            let mut last_ver = 0u64;
            let mut last_wake_seq = initial_wake_seq;
            let mut ticks = 0u64;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                ticks = ticks.wrapping_add(1);
                let mut tray_cmds = Vec::new();
                while let Ok(cmd) = tray_rx.try_recv() {
                    tray_cmds.push(cmd);
                }
                let cur_ver = ctrl_poll.snapshot_version();
                let updated = this.update_in(cx, |app, window, cx| {
                    let mut dirty = false;
                    if cur_ver != last_ver {
                        last_ver = cur_ver;
                        app.snapshot = ctrl_poll.snapshot();
                        dirty = true;
                        if app.snapshot.incoming_wake_seq > last_wake_seq {
                            last_wake_seq = app.snapshot.incoming_wake_seq;
                            let fname = app
                                .snapshot
                                .last_incoming_filename
                                .clone()
                                .unwrap_or_else(|| "新下载任务".to_string());
                            app.switch_page(Page::Downloads, cx);
                            if app.snapshot.config.popup_mini_on_incoming {
                                app.open_mini_widget_ex(cx);
                            } else {
                                app.notify_msg(
                                    format!("已接管外部/浏览器下载: {fname}"),
                                    false,
                                    cx,
                                );
                                crate::tray_win::restore_main_window();
                                window.activate_window();
                            }
                        }
                    }
                    if let Some(t) = &app.toast {
                        if Instant::now() >= t.expires_at {
                            app.toast = None;
                            dirty = true;
                        }
                    }
                    for cmd in tray_cmds {
                        dirty = true;
                        match cmd {
                            TrayCommand::ShowMain => {
                                crate::tray_win::restore_main_window();
                            }
                            TrayCommand::ToggleMiniWidget => {
                                app.open_mini_widget(cx);
                            }
                            TrayCommand::ResumeAll => {
                                app.controller.resume_all();
                                app.snapshot = app.controller.snapshot();
                                app.notify_msg("已从托盘恢复全部任务", false, cx);
                            }
                            TrayCommand::PauseAll => {
                                app.controller.pause_all();
                                app.snapshot = app.controller.snapshot();
                                app.notify_msg("已从托盘暂停全部任务", false, cx);
                            }
                            TrayCommand::ToggleGameMode => {
                                let on = !app.snapshot.game_mode_active;
                                let lim = if on {
                                    app.controller.config().game_mode_limit_kbps
                                } else {
                                    0
                                };
                                let _ = app.controller.set_speed_limit_quick(lim, on);
                                app.snapshot = app.controller.snapshot();
                            }
                            TrayCommand::Quit => {
                                crate::tray_win::mark_force_quit();
                                app.controller.shutdown();
                                cx.quit();
                            }
                        }
                    }
                    if app.cfg_clipboard_monitor && ticks % 4 == 0 {
                        if let Ok(txt) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
                            let trimmed = txt.trim().to_string();
                            if !trimmed.is_empty() && trimmed != app.last_clipboard_seen {
                                app.last_clipboard_seen = trimmed.clone();
                                let looks_like_link = trimmed.starts_with("http://")
                                    || trimmed.starts_with("https://")
                                    || trimmed.starts_with("magnet:?")
                                    || trimmed.starts_with("thunder://")
                                    || parser::share::is_netdisk_share_url(&trimmed);
                                if looks_like_link {
                                    app.omni_input
                                        .update(cx, |s, cx| s.set_value(trimmed.clone(), window, cx));
                                    app.notify_msg(
                                        "剪贴板捕获新下载链接，已填入顶部智能下载栏",
                                        false,
                                        cx,
                                    );
                                    dirty = true;
                                }
                            }
                        }
                    }
                    if dirty {
                        cx.notify();
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();

        let initial_page = match std::env::var("SWIFTPULL_INITIAL_PAGE")
            .ok()
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("new") => Page::NewTask,
            Some("netdisk") => Page::Netdisk,
            Some("media") => Page::MediaHub,
            Some("engines") => Page::Engines,
            Some("linkswift") => Page::LinkSwift,
            Some("stats") => Page::Stats,
            Some("settings") => Page::Settings,
            _ => Page::Downloads,
        };

        let brand_icon = Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../assets/icon-128.png").to_vec(),
        ));

        Self {
            controller,
            snapshot,
            active_page: initial_page,
            settings_tab: SettingsTab::General,
            task_filter: TaskFilter::All,
            netdisk_tab: NetdiskTab::ShareLink,
            toast: None,
            dark_mode: cfg.dark_mode,
            glass_material: cfg.glass_material,
            brand_icon,
            page_anim_seq: 0,
            toast_anim_seq: 0,
            search_input,
            omni_input,
            selected_task_id: None,
            detail_replace_url_input,
            detail_bt_files: Vec::new(),
            detail_bt_peers: Vec::new(),
            detail_sha256: None,
            delete_with_files: cfg.delete_files_on_remove,
            media_tab: MediaHubTab::Video,
            media_url_input,
            media_probe: None,
            media_thumb_image: None,
            media_loading: false,
            media_embed_subs: true,
            sniff_url_input,
            sniffed_items: Vec::new(),
            sniff_loading: false,
            bt_search_input,
            bt_search_results: Vec::new(),
            bt_search_last_query: String::new(),
            bt_search_loading: false,
            rss_url_input,
            rss_keyword_input,
            url_input,
            filename_input,
            save_dir_input,
            cookie_input,
            ua_input,
            referer_input,
            hash_input,
            mirror_urls: Vec::new(),
            resolved_size: None,
            resolved_range: None,
            resolved_origin: SourceOrigin::Manual,
            selected_threads: cfg.default_threads,
            selected_backend: cfg.default_backend,
            manual_backend_selected: false,
            is_resolving: false,
            paste_resolving: false,
            share_text_input,
            share_pwd_input,
            share_result: None,
            share_loading: false,
            qr_session: None,
            qr_status_text: String::new(),
            qr_loading: false,
            qr_generation: 0,
            quark_logged_in,
            baidu_logged_in,
            quark_cookie_input,
            quark_fid_input,
            quark_entries: Vec::new(),
            quark_dir_stack: vec![("根目录".to_string(), "0".to_string())],
            quark_loading: false,
            baidu_cookie_input,
            baidu_dir_input,
            baidu_entries: Vec::new(),
            baidu_loading: false,
            github_url_input,
            netdisk_backend: cfg.default_backend,
            aria2_url_input,
            aria2_secret_input,
            motrix_url_input,
            motrix_secret_input,
            gopeed_url_input,
            gopeed_token_input,
            idm_exe_input,
            idm_ef2_dir_input,
            idm_prefer_ef2: cfg.idm.prefer_ef2_with_headers,
            engine_busy: None,
            all_engines_busy: false,
            cfg_save_dir_input,
            cfg_threads_input,
            cfg_concurrent_input,
            cfg_proxy_input,
            cfg_speed_limit_input,
            cfg_rpc_host_input,
            cfg_rpc_port_input,
            cfg_rpc_secret_input,
            cfg_github_mirrors_input,
            cfg_staging_dir_input,
            cfg_game_limit_input,
            cfg_webhook_input,
            cfg_post_cmd_input,
            cfg_bind_iface_input,
            cfg_drop_pin_input,
            cfg_webdav_url_input,
            cfg_webdav_user_input,
            cfg_webdav_pass_input,
            cfg_rule_domain_input,
            cfg_rule_dir_input,
            cfg_rpc_enabled: cfg.rpc_enabled,
            cfg_auto_update: cfg.auto_check_updates,
            cfg_smart_routing: cfg.smart_routing,
            cfg_auto_categorize: cfg.auto_categorize,
            cfg_auto_failover: cfg.auto_failover,
            cfg_minimize_to_tray: cfg.minimize_to_tray,
            cfg_start_minimized: cfg.start_minimized_to_tray,
            cfg_popup_mini_on_incoming: cfg.popup_mini_on_incoming,
            cfg_mini_auto_hide: cfg.mini_auto_hide_on_idle,
            cfg_auto_launch: cfg.auto_launch,
            mini_widget_open: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            cfg_prevent_sleep: cfg.prevent_sleep,
            cfg_clipboard_monitor: cfg.clipboard_monitor,
            cfg_auto_game_mode: cfg.auto_game_mode,
            cfg_auto_extract: cfg.auto_extract_archives,
            cfg_delete_archive: cfg.delete_archive_after_extract,
            cfg_remote_drop: cfg.remote_drop_enabled,
            cfg_webdav_enabled: cfg.webdav.enabled,
            cfg_post_queue_action: cfg.post_queue_action,
            tracker_syncing: false,
            last_clipboard_seen: String::new(),
            _subscriptions: vec![search_sub],
        }
    }

    pub fn switch_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.active_page != page {
            self.active_page = page;
            self.page_anim_seq = self.page_anim_seq.wrapping_add(1);
            cx.notify();
        }
    }

    pub fn notify_msg(&mut self, msg: impl Into<String>, is_error: bool, cx: &mut Context<Self>) {
        self.toast_anim_seq = self.toast_anim_seq.wrapping_add(1);
        self.toast = Some(Toast {
            message: msg.into(),
            is_error,
            expires_at: Instant::now() + Duration::from_secs(4),
        });
        cx.notify();
    }

    pub fn set_glass_material(
        &mut self,
        material: GlassMaterial,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.glass_material = material;
        window.set_background_appearance(theme_glass::to_window_background(material));
        let mut cfg = self.controller.config();
        cfg.glass_material = material;
        let _ = self.controller.save_config(cfg);
        self.notify_msg(format!("已切换为「{}」窗口材质", material.label()), false, cx);
    }

    pub fn copy_to_clipboard(&mut self, text: &str, label: &str, cx: &mut Context<Self>) {
        match arboard::Clipboard::new().and_then(|mut c| c.set_text(text.to_string())) {
            Ok(()) => self.notify_msg(format!("已复制 {label}"), false, cx),
            Err(e) => self.notify_msg(format!("复制失败: {e}"), true, cx),
        }
    }

    pub fn submit_omni_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.omni_input.read(cx).value().to_string();
        if raw.trim().is_empty() {
            self.paste_and_parse(window, cx);
            return;
        }
        self.omni_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.ingest_smart_text(raw, window, cx);
    }

    pub fn paste_and_parse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.paste_resolving {
            return;
        }
        let Ok(txt) = arboard::Clipboard::new().and_then(|mut c| c.get_text()) else {
            self.notify_msg("剪贴板为空或无法读取文本", true, cx);
            return;
        };
        let raw = txt.trim().to_string();
        if raw.is_empty() {
            self.notify_msg("剪贴板为空或无法读取文本", true, cx);
            return;
        }
        self.ingest_smart_text(raw, window, cx);
    }

    fn ingest_smart_text(&mut self, raw: String, window: &mut Window, cx: &mut Context<Self>) {
        let items = parser::split_batch_inputs(&raw);
        if items.len() > 1 {
            let cfg = self.controller.config();
            let mut added = 0usize;
            for item in items {
                let mut req = DownloadRequest::new(item, cfg.default_save_dir.clone());
                req.threads = cfg.default_threads;
                req.backend = cfg.default_backend;
                req.manual_backend = false;
                if self.controller.submit_task(req).is_ok() {
                    added += 1;
                }
            }
            self.snapshot = self.controller.snapshot();
            self.notify_msg(
                format!("已智能识别并入队 {added} 个任务（自动路由最优引擎与分类目录）"),
                false,
                cx,
            );
            return;
        }

        let single = items.into_iter().next().unwrap_or(raw);
        self.paste_resolving = true;
        self.notify_msg("正在智能识别链接并分配最优引擎...", false, cx);

        let ctrl = self.controller.clone();
        let backend = ctrl.config().default_backend;
        let is_share = parser::share::is_netdisk_share_url(&single);
        let (tx, rx) = tokio::sync::oneshot::channel();

        enum PasteOutcome {
            Direct(core_model::AppResult<ResolvedFile>),
            ShareSingle(core_model::AppResult<ResolvedFile>),
            ShareMulti(ShareParseResult),
            ShareErr(core_model::SwiftPullError),
        }

        ctrl.runtime().spawn(async move {
            let outcome = if is_share {
                match ctrl.parse_share_link_async(single, None).await {
                    Ok(parsed) => {
                        let files: Vec<ShareFileItem> =
                            parsed.items.iter().filter(|it| !it.is_dir).cloned().collect();
                        if files.len() == 1 {
                            match ctrl.resolve_share_item_async(files[0].clone()).await {
                                Ok(resolved) => PasteOutcome::ShareSingle(Ok(resolved)),
                                Err(_) => PasteOutcome::ShareMulti(parsed),
                            }
                        } else {
                            PasteOutcome::ShareMulti(parsed)
                        }
                    }
                    Err(e) => PasteOutcome::ShareErr(e),
                }
            } else {
                PasteOutcome::Direct(ctrl.smart_resolve_async(single, HashMap::new()).await)
            };
            let _ = tx.send(outcome);
        });

        cx.spawn_in(window, async move |this, cx| {
            let outcome = rx.await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.paste_resolving = false;
                match outcome {
                    Ok(PasteOutcome::Direct(Ok(file)))
                    | Ok(PasteOutcome::ShareSingle(Ok(file))) => {
                        app.enqueue_resolved_in_place(file, backend, cx);
                    }
                    Ok(PasteOutcome::Direct(Err(e)))
                    | Ok(PasteOutcome::ShareSingle(Err(e)))
                    | Ok(PasteOutcome::ShareErr(e)) => {
                        app.notify_msg(format!("智能解析失败: {e}"), true, cx);
                    }
                    Ok(PasteOutcome::ShareMulti(parsed)) => {
                        let count = parsed.items.iter().filter(|i| !i.is_dir).count();
                        let label = parsed.provider.label();
                        app.share_result = Some(parsed);
                        app.notify_msg(
                            format!("已解析 {label}（{count} 个文件，如需登录或勾选请在「网盘解析中心」操作）"),
                            false,
                            cx,
                        );
                    }
                    Err(_) => app.notify_msg("智能解析被中断", true, cx),
                }
            });
        })
        .detach();
    }

    pub fn toggle_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dark_mode = !self.dark_mode;
        let mode = if self.dark_mode {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        Theme::change(mode, Some(window), cx);
        let mut cfg = self.controller.config();
        cfg.dark_mode = self.dark_mode;
        let _ = self.controller.save_config(cfg);
        cx.notify();
    }

    pub fn trigger_smart_resolve(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.url_input.read(cx).value().to_string();
        if raw.trim().is_empty() {
            self.notify_msg("请先输入 URL 或 LinkSwift 命令", true, cx);
            return;
        }
        if parser::share::is_netdisk_share_url(&raw) {
            self.share_text_input
                .update(cx, |s, cx| s.set_value(raw, window, cx));
            self.active_page = Page::Netdisk;
            self.netdisk_tab = NetdiskTab::ShareLink;
            self.parse_share_link_ui(window, cx);
            return;
        }
        let mut headers = HashMap::new();
        let ck = self.cookie_input.read(cx).value().to_string();
        if !ck.trim().is_empty() {
            headers.insert("Cookie".to_string(), ck.trim().to_string());
        }
        let ua = self.ua_input.read(cx).value().to_string();
        if !ua.trim().is_empty() {
            headers.insert("User-Agent".to_string(), ua.trim().to_string());
        }
        let rf = self.referer_input.read(cx).value().to_string();
        if !rf.trim().is_empty() {
            headers.insert("Referer".to_string(), rf.trim().to_string());
        }

        self.is_resolving = true;
        cx.notify();

        let ctrl = self.controller.clone();
        let rt = ctrl.runtime();
        let (tx, rx) = tokio::sync::oneshot::channel();
        rt.spawn(async move {
            let res = ctrl.smart_resolve_async(raw, headers).await;
            let _ = tx.send(res);
        });

        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, window, cx| {
                app.is_resolving = false;
                match res {
                    Ok(Ok(file)) => app.apply_resolved_file(file, window, cx),
                    Ok(Err(e)) => app.notify_msg(format!("解析失败: {e}"), true, cx),
                    Err(_) => app.notify_msg("解析任务被中断", true, cx),
                }
            });
        })
        .detach();
    }

    pub fn apply_resolved_file(
        &mut self,
        file: ResolvedFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.url_input
            .update(cx, |s, cx| s.set_value(file.url.clone(), window, cx));
        self.filename_input
            .update(cx, |s, cx| s.set_value(file.filename.clone(), window, cx));
        if let Some(ck) = file.headers.get("Cookie") {
            self.cookie_input
                .update(cx, |s, cx| s.set_value(ck.clone(), window, cx));
        }
        if let Some(ua) = file.headers.get("User-Agent") {
            self.ua_input
                .update(cx, |s, cx| s.set_value(ua.clone(), window, cx));
        }
        if let Some(rf) = file.headers.get("Referer") {
            self.referer_input
                .update(cx, |s, cx| s.set_value(rf.clone(), window, cx));
        }
        if let Some(h) = &file.expected_hash {
            let raw = match h {
                core_model::HashSpec::Sha256(v) => v.clone(),
                core_model::HashSpec::Sha512Base64(v) => v.clone(),
            };
            self.hash_input
                .update(cx, |s, cx| s.set_value(raw, window, cx));
        }
        self.mirror_urls = file.mirror_urls;
        self.resolved_size = file.size;
        self.resolved_range = file.range_supported;
        self.resolved_origin = file.origin;
        self.notify_msg(
            format!(
                "解析成功: {}（镜像 {} 个）",
                file.filename,
                self.mirror_urls.len()
            ),
            false,
            cx,
        );
    }

    pub fn submit_new_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.url_input.read(cx).value().to_string();
        if url.trim().is_empty() {
            self.notify_msg("请输入有效的下载链接", true, cx);
            return;
        }
        let dir_str = self.save_dir_input.read(cx).value().to_string();
        let save_dir = if dir_str.trim().is_empty() {
            self.controller.config().default_save_dir
        } else {
            PathBuf::from(dir_str.trim())
        };
        let filename_val = self.filename_input.read(cx).value().to_string();
        let mut req = DownloadRequest::new(url.trim(), save_dir);
        req.filename = if filename_val.trim().is_empty() {
            None
        } else {
            Some(filename_val.trim().to_string())
        };
        req.mirror_urls = self.mirror_urls.clone();
        req.threads = self.selected_threads;
        req.backend = self.selected_backend;
        req.manual_backend = self.manual_backend_selected;
        req.origin = self.resolved_origin;

        let ck = self.cookie_input.read(cx).value().to_string();
        if !ck.trim().is_empty() {
            req.headers.insert("Cookie".to_string(), ck.trim().to_string());
        }
        let ua = self.ua_input.read(cx).value().to_string();
        if !ua.trim().is_empty() {
            req.headers
                .insert("User-Agent".to_string(), ua.trim().to_string());
        }
        let rf = self.referer_input.read(cx).value().to_string();
        if !rf.trim().is_empty() {
            req.headers
                .insert("Referer".to_string(), rf.trim().to_string());
        }

        let hash_val = self.hash_input.read(cx).value().to_string();
        let ht = hash_val.trim();
        if !ht.is_empty() {
            req.expected_hash = if ht.len() == 64 && ht.chars().all(|c| c.is_ascii_hexdigit()) {
                Some(core_model::HashSpec::Sha256(ht.to_string()))
            } else {
                Some(core_model::HashSpec::Sha512Base64(ht.to_string()))
            };
        }

        match self.controller.submit_task(req) {
            Ok(_) => {
                self.snapshot = self.controller.snapshot();
                self.url_input.update(cx, |s, cx| s.set_value("", window, cx));
                self.filename_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.hash_input.update(cx, |s, cx| s.set_value("", window, cx));
                self.mirror_urls.clear();
                self.resolved_size = None;
                self.resolved_range = None;
                self.resolved_origin = SourceOrigin::Manual;
                self.manual_backend_selected = false;
                self.switch_page(Page::Downloads, cx);
                self.notify_msg("已添加下载任务", false, cx);
            }
            Err(e) => self.notify_msg(format!("添加任务失败: {e}"), true, cx),
        }
    }

    pub fn save_engines_config(&mut self, cx: &mut Context<Self>) {
        let mut cfg = self.controller.config();
        cfg.aria2.url = self.aria2_url_input.read(cx).value().to_string().trim().to_string();
        cfg.aria2.secret = self.aria2_secret_input.read(cx).value().to_string().trim().to_string();
        cfg.motrix.url = self.motrix_url_input.read(cx).value().to_string().trim().to_string();
        cfg.motrix.secret = self.motrix_secret_input.read(cx).value().to_string().trim().to_string();
        cfg.gopeed.base_url = self.gopeed_url_input.read(cx).value().to_string().trim().to_string();
        cfg.gopeed.token = self.gopeed_token_input.read(cx).value().to_string().trim().to_string();
        let idm_exe = self.idm_exe_input.read(cx).value().to_string();
        cfg.idm.exe_path = if idm_exe.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(idm_exe.trim()))
        };
        let ef2_dir = self.idm_ef2_dir_input.read(cx).value().to_string();
        cfg.idm.ef2_export_dir = if ef2_dir.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(ef2_dir.trim()))
        };
        cfg.idm.prefer_ef2_with_headers = self.idm_prefer_ef2;

        match self.controller.save_config(cfg) {
            Ok(()) => self.notify_msg("外部引擎配置已保存并开始测速", false, cx),
            Err(e) => self.notify_msg(format!("保存失败: {e}"), true, cx),
        }
    }

    pub fn start_managed_engine_ui(
        &mut self,
        backend: BackendKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.engine_busy.is_some() || self.all_engines_busy {
            return;
        }
        self.engine_busy = Some(backend);
        self.notify_msg(
            format!("正在准备并启动内置 {} 引擎（首次需从 GitHub 自动下载）...", backend.label()),
            false,
            cx,
        );
        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.install_and_start_managed_engine(backend).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.engine_busy = None;
                app.snapshot = app.controller.snapshot();
                match res {
                    Ok(Ok(msg)) => app.notify_msg(msg, false, cx),
                    Ok(Err(e)) => app.notify_msg(format!("启动失败: {e}"), true, cx),
                    Err(_) => app.notify_msg("操作被中断", true, cx),
                }
            });
        })
        .detach();
    }

    pub fn stop_managed_engine_ui(&mut self, backend: BackendKind, cx: &mut Context<Self>) {
        match self.controller.stop_managed_engine(backend) {
            Ok(()) => {
                self.snapshot = self.controller.snapshot();
                self.notify_msg(format!("已停止内置 {} 引擎", backend.label()), false, cx);
            }
            Err(e) => self.notify_msg(format!("停止失败: {e}"), true, cx),
        }
    }

    pub fn start_all_managed_engines_ui(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.engine_busy.is_some() || self.all_engines_busy {
            return;
        }
        self.all_engines_busy = true;
        self.notify_msg(
            "正在一键安装并静默启动 Aria2 / Motrix / Gopeed 内置引擎...",
            false,
            cx,
        );
        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.install_and_start_all_managed_engines().await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.all_engines_busy = false;
                app.snapshot = app.controller.snapshot();
                match res {
                    Ok(Ok(msg)) => app.notify_msg(msg, false, cx),
                    Ok(Err(e)) => app.notify_msg(format!("一键启动失败: {e}"), true, cx),
                    Err(_) => app.notify_msg("操作被中断", true, cx),
                }
            });
        })
        .detach();
    }

    pub fn save_general_settings(&mut self, cx: &mut Context<Self>) {
        let mut cfg: AppConfig = self.controller.config();
        let save_dir = self.cfg_save_dir_input.read(cx).value().to_string();
        if !save_dir.trim().is_empty() {
            cfg.default_save_dir = PathBuf::from(save_dir.trim());
        }
        if let Ok(t) = self.cfg_threads_input.read(cx).value().trim().parse::<u8>() {
            cfg.default_threads = t.clamp(1, core_model::MAX_THREADS);
            self.selected_threads = cfg.default_threads;
        }
        if let Ok(m) = self.cfg_concurrent_input.read(cx).value().trim().parse::<usize>() {
            cfg.max_concurrent_tasks = m.clamp(1, 16);
        }
        let proxy = self.cfg_proxy_input.read(cx).value().to_string();
        cfg.proxy_url = if proxy.trim().is_empty() {
            None
        } else {
            Some(proxy.trim().to_string())
        };
        if let Ok(lim) = self.cfg_speed_limit_input.read(cx).value().trim().parse::<u64>() {
            cfg.speed_limit_kbps = lim;
        }
        let host = self.cfg_rpc_host_input.read(cx).value().to_string();
        if !host.trim().is_empty() {
            cfg.rpc_host = host.trim().to_string();
        }
        if let Ok(port) = self.cfg_rpc_port_input.read(cx).value().trim().parse::<u16>() {
            cfg.rpc_port = port;
        }
        cfg.rpc_secret = self.cfg_rpc_secret_input.read(cx).value().to_string().trim().to_string();
        cfg.rpc_enabled = self.cfg_rpc_enabled;
        cfg.auto_check_updates = self.cfg_auto_update;
        cfg.smart_routing = self.cfg_smart_routing;
        cfg.auto_categorize = self.cfg_auto_categorize;
        cfg.auto_failover = self.cfg_auto_failover;
        cfg.minimize_to_tray = self.cfg_minimize_to_tray;
        cfg.start_minimized_to_tray = self.cfg_start_minimized;
        cfg.popup_mini_on_incoming = self.cfg_popup_mini_on_incoming;
        cfg.mini_auto_hide_on_idle = self.cfg_mini_auto_hide;
        cfg.auto_launch = self.cfg_auto_launch;
        cfg.prevent_sleep = self.cfg_prevent_sleep;
        cfg.clipboard_monitor = self.cfg_clipboard_monitor;
        cfg.auto_game_mode = self.cfg_auto_game_mode;
        if let Ok(gl) = self.cfg_game_limit_input.read(cx).value().trim().parse::<u64>() {
            cfg.game_mode_limit_kbps = gl;
        }
        let stg = self.cfg_staging_dir_input.read(cx).value().to_string();
        cfg.staging_dir = if stg.trim().is_empty() {
            None
        } else {
            Some(PathBuf::from(stg.trim()))
        };
        cfg.auto_extract_archives = self.cfg_auto_extract;
        cfg.delete_archive_after_extract = self.cfg_delete_archive;
        cfg.post_queue_action = self.cfg_post_queue_action;
        let wh = self.cfg_webhook_input.read(cx).value().to_string();
        cfg.webhook_url = if wh.trim().is_empty() {
            None
        } else {
            Some(wh.trim().to_string())
        };
        let pcmd = self.cfg_post_cmd_input.read(cx).value().to_string();
        cfg.post_download_cmd = if pcmd.trim().is_empty() {
            None
        } else {
            Some(pcmd.trim().to_string())
        };
        let bif = self.cfg_bind_iface_input.read(cx).value().to_string();
        cfg.bind_interface = if bif.trim().is_empty() {
            None
        } else {
            Some(bif.trim().to_string())
        };
        cfg.remote_drop_enabled = self.cfg_remote_drop;
        let pin = self.cfg_drop_pin_input.read(cx).value().to_string();
        if !pin.trim().is_empty() {
            cfg.remote_drop_pin = pin.trim().to_string();
        }
        cfg.webdav.enabled = self.cfg_webdav_enabled;
        cfg.webdav.base_url = self.cfg_webdav_url_input.read(cx).value().trim().to_string();
        cfg.webdav.username = self.cfg_webdav_user_input.read(cx).value().trim().to_string();
        cfg.webdav.password = self.cfg_webdav_pass_input.read(cx).value().to_string();
        cfg.dark_mode = self.dark_mode;
        let mirrors_raw = self.cfg_github_mirrors_input.read(cx).value().to_string();
        cfg.github_mirrors = mirrors_raw
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();

        match self.controller.save_config(cfg) {
            Ok(()) => self.notify_msg("系统设置已保存，现有未完成任务已同步新配置", false, cx),
            Err(e) => self.notify_msg(format!("保存设置失败: {e}"), true, cx),
        }
    }

    pub fn check_updates_ui(&mut self, cx: &mut Context<Self>) {
        let ctrl = self.controller.clone();
        self.notify_msg("正在检测 GitHub 最新版本...", false, cx);
        ctrl.runtime().spawn(async move {
            ctrl.check_updates_async(false).await;
        });
    }

    pub fn apply_update_ui(&mut self, cx: &mut Context<Self>) {
        let ctrl = self.controller.clone();
        self.notify_msg("正在下载并校验更新包，完成后将自动重启...", false, cx);
        ctrl.runtime().spawn(async move {
            let _ = ctrl.download_and_apply_update_async().await;
        });
    }

    pub fn parse_share_link_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.share_text_input.read(cx).value().to_string();
        if raw.trim().is_empty() {
            self.notify_msg("请粘贴网盘分享链接或整段分享文本", true, cx);
            return;
        }
        let pwd_raw = self.share_pwd_input.read(cx).value().to_string();
        let passcode = if pwd_raw.trim().is_empty() {
            None
        } else {
            Some(pwd_raw.trim().to_string())
        };
        self.share_loading = true;
        cx.notify();

        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.parse_share_link_async(raw, passcode).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.share_loading = false;
                match res {
                    Ok(Ok(parsed)) => {
                        let count = parsed.items.len();
                        let label = parsed.provider.label();
                        app.share_result = Some(parsed);
                        app.notify_msg(format!("已免登录解析 {label}（{count} 个条目）"), false, cx);
                    }
                    Ok(Err(e)) => app.notify_msg(format!("分享解析失败: {e}"), true, cx),
                    Err(_) => app.notify_msg("请求中断", true, cx),
                }
            });
        })
        .detach();
    }

    pub fn download_share_item_ui(
        &mut self,
        item: ShareFileItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let backend = self.netdisk_backend;
        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.resolve_share_item_async(item).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| match res {
                Ok(Ok(file)) => app.enqueue_resolved(file, backend, cx),
                Ok(Err(e)) => app.notify_msg(format!("获取直链失败: {e}"), true, cx),
                Err(_) => app.notify_msg("请求中断", true, cx),
            });
        })
        .detach();
    }

    pub fn close_qr_login(&mut self, cx: &mut Context<Self>) {
        self.qr_generation = self.qr_generation.wrapping_add(1);
        self.qr_session = None;
        self.qr_loading = false;
        self.qr_status_text.clear();
        cx.notify();
    }

    pub fn start_qr_login(
        &mut self,
        provider: QrProvider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.qr_generation = self.qr_generation.wrapping_add(1);
        let qr_gen = self.qr_generation;
        self.qr_loading = true;
        self.qr_session = None;
        self.qr_status_text = format!("正在获取{}登录二维码...", provider.label());
        cx.notify();

        let ctrl = self.controller.clone();
        let ctrl_create = ctrl.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl_create.runtime().spawn(async move {
            let _ = tx.send(ctrl_create.qr_create_async(provider).await);
        });

        cx.spawn_in(window, async move |this, cx| {
            let created = rx.await;
            let session_opt = this
                .update_in(cx, |app, _, cx| {
                    if app.qr_generation != qr_gen {
                        return None;
                    }
                    app.qr_loading = false;
                    match created {
                        Ok(Ok(session)) => {
                            app.qr_status_text = session.hint.clone();
                            app.qr_session = Some(session.clone());
                            cx.notify();
                            Some(session)
                        }
                        Ok(Err(e)) => {
                            app.qr_status_text.clear();
                            app.notify_msg(format!("获取二维码失败: {e}"), true, cx);
                            None
                        }
                        Err(_) => {
                            app.qr_status_text.clear();
                            None
                        }
                    }
                })
                .ok()
                .flatten();

            let Some(session) = session_opt else {
                return;
            };

            // Poll login status every 1.5s until confirmed, expired, or cancelled.
            for _ in 0..80 {
                cx.background_executor()
                    .timer(Duration::from_millis(1500))
                    .await;
                let still_active = this
                    .update(cx, |app, _| app.qr_generation == qr_gen)
                    .unwrap_or(false);
                if !still_active {
                    return;
                }

                let ctrl_poll = ctrl.clone();
                let sess_poll = session.clone();
                let (ptx, prx) = tokio::sync::oneshot::channel();
                ctrl_poll.runtime().spawn(async move {
                    let _ = ptx.send(ctrl_poll.qr_poll_async(sess_poll).await);
                });
                let poll_res = prx.await;

                let done = this
                    .update_in(cx, |app, window, cx| {
                        if app.qr_generation != qr_gen {
                            return true;
                        }
                        match poll_res {
                            Ok(Ok(QrPollState::Waiting)) => false,
                            Ok(Ok(QrPollState::Scanned)) => {
                                app.qr_status_text = "已扫码，请在手机上点击确认登录...".to_string();
                                cx.notify();
                                false
                            }
                            Ok(Ok(QrPollState::Expired)) => {
                                app.qr_status_text = "二维码已过期，请点击「刷新二维码」重试".to_string();
                                cx.notify();
                                true
                            }
                            Ok(Ok(QrPollState::Confirmed { cookie, account_name })) => {
                                match session.provider {
                                    QrProvider::Quark => {
                                        app.quark_logged_in = true;
                                        app.quark_cookie_input
                                            .update(cx, |s, cx| s.set_value(cookie, window, cx));
                                    }
                                    QrProvider::Baidu => {
                                        app.baidu_logged_in = true;
                                        app.baidu_cookie_input
                                            .update(cx, |s, cx| s.set_value(cookie, window, cx));
                                    }
                                }
                                app.qr_session = None;
                                app.qr_status_text.clear();
                                let who = account_name
                                    .map(|n| format!("（{n}）"))
                                    .unwrap_or_default();
                                app.notify_msg(
                                    format!(
                                        "{}扫码登录成功{who}！凭据已加密保存，现在可直接点「直接下载」",
                                        session.provider.label()
                                    ),
                                    false,
                                    cx,
                                );
                                true
                            }
                            Ok(Err(e)) => {
                                app.qr_status_text = format!("轮询异常: {e}");
                                cx.notify();
                                false
                            }
                            Err(_) => true,
                        }
                    })
                    .unwrap_or(true);
                if done {
                    return;
                }
            }
        })
        .detach();
    }

    pub fn load_quark_dir(&mut self, fid: String, label: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let ck = self.quark_cookie_input.read(cx).value().to_string();
        let _ = self.controller.save_quark_cookie(&ck);
        self.quark_fid_input.update(cx, |s, cx| s.set_value(fid.clone(), window, cx));
        if let Some(lbl) = label {
            self.quark_dir_stack.push((lbl, fid.clone()));
        }
        self.quark_loading = true;
        cx.notify();

        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.quark_list(fid).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.quark_loading = false;
                match res {
                    Ok(Ok(entries)) => {
                        app.quark_entries = entries;
                        app.notify_msg("夸克目录已刷新", false, cx);
                    }
                    Ok(Err(e)) => app.notify_msg(format!("夸克列表失败: {e}"), true, cx),
                    Err(_) => app.notify_msg("请求中断", true, cx),
                }
            });
        })
        .detach();
    }

    pub fn download_quark_file(&mut self, fid: String, window: &mut Window, cx: &mut Context<Self>) {
        let ck = self.quark_cookie_input.read(cx).value().to_string();
        let _ = self.controller.save_quark_cookie(&ck);
        let backend = self.netdisk_backend;
        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.quark_resolve(fid).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| match res {
                Ok(Ok(file)) => app.enqueue_resolved(file, backend, cx),
                Ok(Err(e)) => app.notify_msg(format!("夸克解析失败: {e}"), true, cx),
                Err(_) => app.notify_msg("请求中断", true, cx),
            });
        })
        .detach();
    }

    pub fn load_baidu_dir(&mut self, dir: String, window: &mut Window, cx: &mut Context<Self>) {
        let ck = self.baidu_cookie_input.read(cx).value().to_string();
        let _ = self.controller.save_baidu_cookie(&ck);
        self.baidu_dir_input.update(cx, |s, cx| s.set_value(dir.clone(), window, cx));
        self.baidu_loading = true;
        cx.notify();

        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.baidu_list(dir).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.baidu_loading = false;
                match res {
                    Ok(Ok(entries)) => {
                        app.baidu_entries = entries;
                        app.notify_msg("百度目录已刷新", false, cx);
                    }
                    Ok(Err(e)) => app.notify_msg(format!("百度列表失败: {e}"), true, cx),
                    Err(_) => app.notify_msg("请求中断", true, cx),
                }
            });
        })
        .detach();
    }

    pub fn download_baidu_file(&mut self, fs_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let ck = self.baidu_cookie_input.read(cx).value().to_string();
        let _ = self.controller.save_baidu_cookie(&ck);
        let backend = self.netdisk_backend;
        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.baidu_resolve(fs_id).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| match res {
                Ok(Ok(file)) => app.enqueue_resolved(file, backend, cx),
                Ok(Err(e)) => app.notify_msg(format!("百度解析失败: {e}"), true, cx),
                Err(_) => app.notify_msg("请求中断", true, cx),
            });
        })
        .detach();
    }

    pub fn resolve_and_download_github(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.github_url_input.read(cx).value().to_string();
        if url.trim().is_empty() {
            self.notify_msg("请输入 GitHub Release 下载链接", true, cx);
            return;
        }
        let backend = self.netdisk_backend;
        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.smart_resolve_async(url, HashMap::new()).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| match res {
                Ok(Ok(file)) => app.enqueue_resolved(file, backend, cx),
                Ok(Err(e)) => app.notify_msg(format!("GitHub 解析失败: {e}"), true, cx),
                Err(_) => app.notify_msg("请求中断", true, cx),
            });
        })
        .detach();
    }

    fn enqueue_resolved(&mut self, file: ResolvedFile, backend: BackendKind, cx: &mut Context<Self>) {
        let cfg = self.controller.config();
        let mut req = DownloadRequest::new(file.url, cfg.default_save_dir);
        req.mirror_urls = file.mirror_urls;
        req.filename = Some(file.filename.clone());
        req.headers = file.headers;
        req.threads = cfg.default_threads;
        req.backend = backend;
        req.expected_hash = file.expected_hash;
        req.origin = file.origin;
        match self.controller.submit_task(req) {
            Ok(_) => {
                self.snapshot = self.controller.snapshot();
                self.switch_page(Page::Downloads, cx);
                self.notify_msg(format!("已推送任务: {} → {}", file.filename, backend.label()), false, cx);
            }
            Err(e) => self.notify_msg(format!("创建任务失败: {e}"), true, cx),
        }
    }

    fn enqueue_resolved_in_place(
        &mut self,
        file: ResolvedFile,
        backend: BackendKind,
        cx: &mut Context<Self>,
    ) {
        let cfg = self.controller.config();
        let mut req = DownloadRequest::new(file.url, cfg.default_save_dir);
        req.mirror_urls = file.mirror_urls;
        req.filename = Some(file.filename.clone());
        req.headers = file.headers;
        req.threads = cfg.default_threads;
        req.backend = backend;
        req.expected_hash = file.expected_hash;
        req.origin = file.origin;
        match self.controller.submit_task(req) {
            Ok(_) => {
                self.snapshot = self.controller.snapshot();
                self.notify_msg(
                    format!("已解析并开始下载: {} → {}", file.filename, backend.label()),
                    false,
                    cx,
                );
            }
            Err(e) => self.notify_msg(format!("创建任务失败: {e}"), true, cx),
        }
    }

    pub fn import_torrent_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("选择 BT 种子 (.torrent) 或 Metalink 文件".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let files: Vec<PathBuf> = paths
                .into_iter()
                .filter(|p| {
                    p.extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .is_some_and(|e| matches!(e.as_str(), "torrent" | "metalink" | "meta4"))
                })
                .collect();
            let _ = this.update_in(cx, |app, _, cx| {
                if files.is_empty() {
                    app.notify_msg("请选择 .torrent / .metalink / .meta4 文件", true, cx);
                    return;
                }
                let cfg = app.controller.config();
                let mut added = 0usize;
                let mut last_err = None;
                for path in files {
                    let path_str = path.to_string_lossy().into_owned();
                    let filename = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| core_model::infer_filename_from_url(&path_str));
                    let origin = if core_model::is_metalink_target(&path_str) {
                        SourceOrigin::Metalink
                    } else {
                        SourceOrigin::BitTorrent
                    };
                    let mut req = DownloadRequest::new(path_str, cfg.default_save_dir.clone());
                    req.filename = Some(filename);
                    req.threads = cfg.default_threads;
                    req.backend = BackendKind::Aria2;
                    req.manual_backend = false;
                    req.origin = origin;
                    match app.controller.submit_task(req) {
                        Ok(_) => added += 1,
                        Err(e) => last_err = Some(e.to_string()),
                    }
                }
                app.snapshot = app.controller.snapshot();
                if added > 0 {
                    app.switch_page(Page::Downloads, cx);
                    app.notify_msg(
                        format!("已导入 {added} 个种子/Metalink 任务（自动由内置 Aria2 调度）"),
                        false,
                        cx,
                    );
                } else if let Some(err) = last_err {
                    app.notify_msg(format!("导入种子失败: {err}"), true, cx);
                }
            });
        })
        .detach();
    }

    pub fn pick_folder_into_input(
        &mut self,
        target: Entity<InputState>,
        prompt: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(dir) = paths.into_iter().next() else {
                return;
            };
            let value = dir.to_string_lossy().into_owned();
            let _ = cx.update(|window, cx| {
                target.update(cx, |s, cx| {
                    s.set_value(value, window, cx);
                });
            });
        })
        .detach();
    }

    pub fn filtered_tasks(&self, cx: &App) -> Vec<core_model::DownloadTask> {
        let query = self.search_input.read(cx).value().to_string().to_lowercase();
        self.snapshot
            .tasks
            .iter()
            .filter(|t| match self.task_filter {
                TaskFilter::All => true,
                TaskFilter::Active => matches!(
                    t.status,
                    TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::Verifying
                ),
                TaskFilter::Queued => t.status == TaskStatus::Queued,
                TaskFilter::Completed => {
                    matches!(t.status, TaskStatus::Completed | TaskStatus::DispatchedExternal)
                }
                TaskFilter::Failed => t.status == TaskStatus::Failed,
            })
            .filter(|t| {
                if query.is_empty() {
                    true
                } else {
                    t.filename.to_lowercase().contains(&query)
                        || t.url.to_lowercase().contains(&query)
                        || t.origin.label().to_lowercase().contains(&query)
                        || t.backend.label().to_lowercase().contains(&query)
                }
            })
            .cloned()
            .collect()
    }

    pub fn open_folder(&self, path: &PathBuf) {
        let _ = std::process::Command::new("explorer").arg(path).spawn();
    }

    pub fn open_external_url(&self, url: &str) {
        let trimmed = url.trim();
        if trimmed.is_empty() {
            return;
        }
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", trimmed])
                .creation_flags(0x0800_0000)
                .spawn();
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = std::process::Command::new("xdg-open").arg(trimmed).spawn();
        }
    }

    pub fn pause_or_resume(&mut self, id: TaskId, status: TaskStatus, cx: &mut Context<Self>) {
        let res = if status.is_active() {
            self.controller.pause_task(&id)
        } else {
            self.controller.resume_task(&id)
        };
        if let Err(e) = res {
            self.notify_msg(format!("操作失败: {e}"), true, cx);
        } else {
            self.snapshot = self.controller.snapshot();
            cx.notify();
        }
    }

    pub fn remove_task(&mut self, id: TaskId, cx: &mut Context<Self>) {
        let del_files = self.delete_with_files;
        if self.selected_task_id.as_ref() == Some(&id) {
            self.selected_task_id = None;
        }
        let _ = self.controller.remove_task(&id, del_files);
        self.snapshot = self.controller.snapshot();
        self.notify_msg(
            if del_files {
                "任务及本地文件已一并删除"
            } else {
                "任务已移除（保留本地文件）"
            },
            false,
            cx,
        );
    }

    pub fn open_mini_widget(&mut self, cx: &mut Context<Self>) {
        self.open_mini_widget_ex(cx);
        self.notify_msg("已弹出右上角可拖动液态玻璃悬浮窗", false, cx);
    }

    pub fn open_mini_widget_ex(&mut self, cx: &mut Context<Self>) {
        use std::sync::atomic::Ordering;
        if self.mini_widget_open.swap(true, Ordering::SeqCst) {
            return;
        }
        let ctrl = self.controller.clone();
        let flag = self.mini_widget_open.clone();
        let win_w = px(376.);
        let win_h = px(136.);
        let (x, y) = cx
            .primary_display()
            .map(|d| {
                let b = d.bounds();
                ((b.right() - win_w - px(20.)).max(px(16.)), b.top() + px(24.))
            })
            .unwrap_or((px(1160.), px(24.)));
        let bounds = Bounds::new(point(x, y), size(win_w, win_h));
        let opts = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            kind: WindowKind::PopUp,
            focus: false,
            titlebar: None,
            window_background: WindowBackgroundAppearance::Blurred,
            ..Default::default()
        };
        let flag_err = self.mini_widget_open.clone();
        let task = gpui_kit::open_window(opts, cx, move |window, cx| {
            cx.new(|cx| MiniWidgetView::new(ctrl.clone(), flag.clone(), window, cx))
        });
        cx.spawn(async move |_, _| {
            if task.await.is_err() {
                flag_err.store(false, Ordering::SeqCst);
            }
        })
        .detach();
    }

    pub fn locate_browser_extension_dir(&self) -> Option<PathBuf> {
        let mut candidates = Vec::new();
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                candidates.push(dir.join("extensions").join("swiftpull-browser-ext"));
            }
        }
        if let Ok(cwd) = std::env::current_dir() {
            candidates.push(cwd.join("extensions").join("swiftpull-browser-ext"));
        }
        candidates.push(PathBuf::from(r"D:\SwiftPull\extensions\swiftpull-browser-ext"));
        candidates.push(PathBuf::from(r"d:\逆向\SwiftPull\extensions\swiftpull-browser-ext"));
        candidates
            .into_iter()
            .find(|p| p.join("manifest.json").is_file())
    }

    pub fn open_browser_extension_dir(&mut self, cx: &mut Context<Self>) {
        if let Some(dir) = self.locate_browser_extension_dir() {
            self.open_folder(&dir);
            self.notify_msg(
                "已打开扩展目录，请拖入浏览器扩展页或点击「加载已解压的扩展程序」",
                false,
                cx,
            );
        } else {
            self.notify_msg("未找到内置扩展目录，请重新下载完整便携包", true, cx);
        }
    }

    pub fn copy_browser_extension_dir(&mut self, cx: &mut Context<Self>) {
        if let Some(dir) = self.locate_browser_extension_dir() {
            let s = dir.to_string_lossy().into_owned();
            self.copy_to_clipboard(&s, "浏览器扩展目录路径", cx);
        } else {
            self.notify_msg("未找到内置扩展目录，请重新下载完整便携包", true, cx);
        }
    }

    pub fn install_browser_extension_ui(&mut self, browser: TargetBrowser, cx: &mut Context<Self>) {
        let Some(ext_dir) = self.locate_browser_extension_dir() else {
            self.notify_msg("未找到内置浏览器扩展目录（extensions/swiftpull-browser-ext）", true, cx);
            return;
        };
        let ext_path_str = ext_dir.to_string_lossy().into_owned();
        cx.write_to_clipboard(ClipboardItem::new_string(ext_path_str.clone()));

        let Some(browser_exe) = find_windows_browser_exe(browser) else {
            self.open_folder(&ext_dir);
            self.notify_msg(
                format!(
                    "未检测到本机 {} 安装路径，已复制扩展路径并打开目录，请手动在浏览器扩展页加载",
                    browser.label()
                ),
                true,
                cx,
            );
            return;
        };

        let mut cmd = std::process::Command::new(&browser_exe);
        cmd.arg(format!("--load-extension={ext_path_str}"))
            .arg(browser.extensions_url());
        match cmd.spawn() {
            Ok(_) => {
                // Also open parent folder selecting swiftpull-browser-ext so user can drag-drop directly if browser was already open
                let _ = std::process::Command::new("explorer")
                    .arg(format!("/select,{ext_path_str}"))
                    .spawn();
                self.notify_msg(
                    format!(
                        "已拉起 {} 扩展页并复制路径！开启「开发人员模式」后将文件夹拖入扩展页或点「加载解压缩的扩展」→ Ctrl+V 即可",
                        browser.label()
                    ),
                    false,
                    cx,
                );
            }
            Err(e) => {
                self.open_folder(&ext_dir);
                self.notify_msg(
                    format!("启动 {} 失败（已打开扩展目录）: {e}", browser.label()),
                    true,
                    cx,
                );
            }
        }
    }

    pub fn open_task_detail(&mut self, id: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_task_id = Some(id.clone());
        self.detail_sha256 = None;
        self.detail_bt_files.clear();
        self.detail_bt_peers.clear();
        self.detail_replace_url_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
        self.refresh_bt_detail_ui(id, window, cx);
    }

    pub fn replace_selected_task_url_ui(
        &mut self,
        id: TaskId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let new_url = self.detail_replace_url_input.read(cx).value().to_string();
        match self.controller.replace_task_url(&id, new_url, None) {
            Ok(()) => {
                self.detail_replace_url_input
                    .update(cx, |s, cx| s.set_value("", window, cx));
                self.snapshot = self.controller.snapshot();
                self.notify_msg("已无损替换新直链并从已下载分片续传", false, cx);
            }
            Err(e) => self.notify_msg(format!("换链失败: {e}"), true, cx),
        }
    }

    pub fn compute_task_sha256_ui(&mut self, id: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let ctrl = self.controller.clone();
        self.notify_msg("正在计算本地文件 SHA-256...", false, cx);
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn_blocking(move || {
            let _ = tx.send(ctrl.compute_task_sha256(&id));
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| match res {
                Ok(Ok(hash)) => {
                    app.detail_sha256 = Some(hash);
                    app.notify_msg("SHA-256 校验值已计算完成", false, cx);
                }
                Ok(Err(e)) => app.notify_msg(format!("校验失败: {e}"), true, cx),
                Err(_) => {}
            });
        })
        .detach();
    }

    pub fn refresh_bt_detail_ui(&mut self, id: TaskId, window: &mut Window, cx: &mut Context<Self>) {
        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let files = ctrl.get_bt_files_async(&id).await.unwrap_or_default();
            let peers = ctrl.get_bt_peers_async(&id).await.unwrap_or_default();
            let _ = tx.send((files, peers));
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok((files, peers)) = rx.await {
                let _ = this.update_in(cx, |app, _, cx| {
                    app.detail_bt_files = files;
                    app.detail_bt_peers = peers;
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub fn toggle_bt_sequential_ui(
        &mut self,
        id: TaskId,
        sequential: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.update_bt_options_async(&id, None, sequential).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(res) = rx.await {
                let _ = this.update_in(cx, |app, _, cx| match res {
                    Ok(()) => {
                        app.snapshot = app.controller.snapshot();
                        app.notify_msg(
                            if sequential {
                                "已开启 BT 顺序下载（优先首尾片，支持边下边播）"
                            } else {
                                "已关闭 BT 顺序下载"
                            },
                            false,
                            cx,
                        );
                    }
                    Err(e) => app.notify_msg(format!("设置失败: {e}"), true, cx),
                });
            }
        })
        .detach();
    }

    pub fn sync_trackers_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tracker_syncing {
            return;
        }
        self.tracker_syncing = true;
        self.notify_msg("正在拉取最新 100+ 公共 BT Tracker 列表...", false, cx);
        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.sync_trackers_async().await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.tracker_syncing = false;
                app.snapshot = app.controller.snapshot();
                match res {
                    Ok(Ok(n)) => app.notify_msg(format!("已同步 {n} 个高可用 Tracker 并热注入 Aria2"), false, cx),
                    Ok(Err(e)) => app.notify_msg(format!("同步 Tracker 失败: {e}"), true, cx),
                    Err(_) => {}
                }
            });
        })
        .detach();
    }

    pub fn add_site_rule_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let domain = self.cfg_rule_domain_input.read(cx).value().trim().to_string();
        if domain.is_empty() {
            self.notify_msg("请输入域名匹配模式（如 *.quark.cn）", true, cx);
            return;
        }
        let dir_raw = self.cfg_rule_dir_input.read(cx).value().trim().to_string();
        let save_dir = if dir_raw.is_empty() {
            None
        } else {
            Some(PathBuf::from(dir_raw))
        };
        let mut cfg = self.controller.config();
        cfg.site_rules.push(SiteRule {
            id: new_task_id(),
            domain_pattern: domain,
            backend: None,
            threads: None,
            proxy_mode: SiteProxyMode::Direct,
            save_dir,
            speed_limit_kbps: 0,
            headers: HashMap::new(),
            enabled: true,
        });
        let _ = self.controller.save_config(cfg);
        self.cfg_rule_domain_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.cfg_rule_dir_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.snapshot = self.controller.snapshot();
        self.notify_msg("已添加站点直连与目录规则", false, cx);
    }

    pub fn probe_media_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.media_url_input.read(cx).value().trim().to_string();
        if url.is_empty() {
            self.notify_msg("请输入视频页面链接", true, cx);
            return;
        }
        self.media_loading = true;
        self.media_thumb_image = None;
        self.notify_msg("正在调用内置 yt-dlp 解析画质列表（首次将自动下载 yt-dlp.exe）...", false, cx);
        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.probe_media_async(url).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let thumb_job = this
                .update_in(cx, |app, _, cx| {
                    app.media_loading = false;
                    match res {
                        Ok(Ok(probe)) => {
                            let n = probe.formats.len();
                            let job = probe
                                .thumbnail
                                .clone()
                                .map(|t| (t, probe.url.clone(), app.controller.clone()));
                            app.media_probe = Some(probe);
                            app.notify_msg(format!("媒体解析成功（共 {n} 种可选画质/音轨）"), false, cx);
                            job
                        }
                        Ok(Err(e)) => {
                            app.notify_msg(format!("媒体解析失败: {e}"), true, cx);
                            None
                        }
                        Err(_) => None,
                    }
                })
                .ok()
                .flatten();

            if let Some((thumb_url, page_url, ctrl_img)) = thumb_job {
                let (itx, irx) = tokio::sync::oneshot::channel();
                ctrl_img.runtime().spawn(async move {
                    let _ = itx.send(ctrl_img.fetch_media_thumbnail_async(thumb_url, page_url).await);
                });
                if let Ok(Ok(bytes)) = irx.await {
                    if let Some(fmt) = detect_gpui_image_format(&bytes) {
                        let image = Arc::new(Image::from_bytes(fmt, bytes));
                        let _ = this.update_in(cx, |app, _, cx| {
                            app.media_thumb_image = Some(image);
                            cx.notify();
                        });
                    }
                }
            }
        })
        .detach();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn download_media_format_ui(
        &mut self,
        url: String,
        title: String,
        format_id: String,
        format_label: String,
        ext: String,
        direct_url: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let embed_subs = self.media_embed_subs;
        let cfg = self.controller.config();
        let save_dir = if matches!(ext.to_ascii_lowercase().as_str(), "mp3" | "m4a" | "flac" | "wav") {
            cfg.default_save_dir.join("音频音乐")
        } else {
            cfg.default_save_dir.join("视频影音")
        };
        let is_direct = direct_url.is_some();
        match self.controller.submit_media_download_task(
            url,
            title,
            format_id,
            format_label,
            ext,
            embed_subs,
            save_dir,
            direct_url,
        ) {
            Ok(_) => {
                self.snapshot = self.controller.snapshot();
                self.switch_page(Page::Downloads, cx);
                self.notify_msg(
                    if is_direct {
                        "已创建无水印高速多线程任务，正在「下载任务」中实时下载"
                    } else {
                        "已创建媒体下载任务，正在「下载任务」中实时显示进度"
                    },
                    false,
                    cx,
                );
            }
            Err(e) => {
                self.notify_msg(format!("创建媒体下载任务失败: {e}"), true, cx);
            }
        }
    }

    pub fn sniff_page_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.sniff_url_input.read(cx).value().trim().to_string();
        if url.is_empty() {
            self.notify_msg("请输入要嗅探的网页链接", true, cx);
            return;
        }
        self.sniff_loading = true;
        self.notify_msg("正在抓取网页并嗅探全部可下载资源...", false, cx);
        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.sniff_page_async(url).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.sniff_loading = false;
                match res {
                    Ok(Ok(list)) => {
                        let n = list.len();
                        app.sniffed_items = list;
                        app.notify_msg(format!("嗅探完成，共发现 {n} 个可下载资源"), false, cx);
                    }
                    Ok(Err(e)) => app.notify_msg(format!("网页嗅探失败: {e}"), true, cx),
                    Err(_) => {}
                }
            });
        })
        .detach();
    }

    pub fn search_torrents_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let q = self.bt_search_input.read(cx).value().trim().to_string();
        if q.is_empty() {
            self.notify_msg("请输入搜索关键词", true, cx);
            return;
        }
        self.bt_search_loading = true;
        self.bt_search_last_query = q.clone();
        self.notify_msg("正在并行检索多源 BT 索引（Nyaa + APIBay）...", false, cx);
        let ctrl = self.controller.clone();
        let q_for_msg = q.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.search_torrents_async(q).await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.bt_search_loading = false;
                match res {
                    Ok(Ok(list)) => {
                        let n = list.len();
                        app.bt_search_results = list;
                        if n > 0 {
                            app.notify_msg(
                                format!("搜索完成，找到 {n} 条与「{q_for_msg}」相关的 BT 资源"),
                                false,
                                cx,
                            );
                        } else {
                            app.notify_msg(
                                format!("未找到与「{q_for_msg}」匹配的公开 BT 种子，请尝试换关键词或英文名"),
                                true,
                                cx,
                            );
                        }
                    }
                    Ok(Err(e)) => app.notify_msg(format!("搜索失败: {e}"), true, cx),
                    Err(_) => {}
                }
            });
        })
        .detach();
    }

    pub fn check_rss_ui(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notify_msg("正在检查全部 RSS 订阅源...", false, cx);
        let ctrl = self.controller.clone();
        let (tx, rx) = tokio::sync::oneshot::channel();
        ctrl.runtime().spawn(async move {
            let _ = tx.send(ctrl.check_rss_feeds_async().await);
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = rx.await;
            let _ = this.update_in(cx, |app, _, cx| {
                app.snapshot = app.controller.snapshot();
                match res {
                    Ok(Ok(n)) => app.notify_msg(format!("RSS 检查完成，自动新增 {n} 个下载任务"), false, cx),
                    Ok(Err(e)) => app.notify_msg(format!("RSS 检查失败: {e}"), true, cx),
                    Err(_) => {}
                }
            });
        })
        .detach();
    }

    pub fn handle_dropped_paths(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let cfg = self.controller.config();
        let mut added = 0usize;
        for p in paths.paths() {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase())
                .unwrap_or_default();
            if matches!(ext.as_str(), "torrent" | "metalink" | "meta4") {
                let req = DownloadRequest::new(
                    p.to_string_lossy().into_owned(),
                    cfg.default_save_dir.clone(),
                );
                if self.controller.submit_task(req).is_ok() {
                    added += 1;
                }
            } else if ext == "txt" {
                if let Ok(content) = std::fs::read_to_string(p) {
                    for line in parser::split_batch_inputs(&content) {
                        let req = DownloadRequest::new(line, cfg.default_save_dir.clone());
                        if self.controller.submit_task(req).is_ok() {
                            added += 1;
                        }
                    }
                }
            }
        }
        if added > 0 {
            self.snapshot = self.controller.snapshot();
            self.switch_page(Page::Downloads, cx);
            self.notify_msg(format!("拖放导入成功：已入队 {added} 个下载任务"), false, cx);
        }
    }

    fn nav_item(
        &self,
        id: &'static str,
        page: Page,
        icon: IconName,
        badge_count: Option<usize>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.active_page == page;
        let t = theme_glass::tokens(self.dark_mode, self.glass_material);
        let fg = if active {
            t.accent_start
        } else {
            cx.theme().muted_foreground
        };
        let mut row = h_flex()
            .id(id)
            .relative()
            .w_full()
            .px_3()
            .py_2()
            .gap_2p5()
            .rounded_xl()
            .items_center()
            .justify_between()
            .cursor_pointer()
            .border_1()
            .border_color(if active { t.border_strong } else { transparent_black() })
            .when(active, |el| {
                el.bg(t.active_nav_bg).shadow(vec![BoxShadow {
                    color: Hsla::from(rgba(if self.dark_mode { 0xffffff2e } else { 0xffffffdd })),
                    offset: point(px(0.), px(1.)),
                    blur_radius: px(1.),
                    spread_radius: px(0.),
                    inset: true,
                }])
            })
            .hover(move |s| s.bg(t.card_hover_bg).border_color(t.border))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.switch_page(page, cx);
            }));

        if active {
            let indicator = div()
                .w(px(3.))
                .rounded_full()
                .bg(linear_gradient(
                    180.0,
                    linear_color_stop(t.accent_start, 0.0),
                    linear_color_stop(t.accent_end, 1.0),
                ))
                .with_spring(
                    SharedString::from(format!("nav-ind-{id}")),
                    SpringAnimation::new(SpringConfig::new(280.0, 22.0, 1.0))
                        .to(px(16.0))
                        .from(px(4.0)),
                    |el, h| el.h(h),
                );
            row = row.child(indicator);
        }

        row.child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2p5()
                .items_center()
                .child(div().text_color(fg).child(icon))
                .child(
                    div()
                        .text_sm()
                        .truncate()
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active {
                            cx.theme().foreground
                        } else {
                            cx.theme().muted_foreground
                        })
                        .child(page.title()),
                ),
        )
        .when_some(badge_count.filter(|&n| n > 0), |el, n| {
            el.child(Tag::primary().rounded_full().child(n.to_string()))
        })
    }
}

impl Render for SwiftPullApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let active_count = self.snapshot.active_count();
        let running_count = self.snapshot.running_count();
        let queued_count = self.snapshot.queued_count();
        let max_conc = self.snapshot.config.max_concurrent_tasks;
        let total_speed = self.snapshot.total_speed_bps();
        let speed_history = self.snapshot.speed_history.clone();
        let rpc_online = self.snapshot.rpc_online;
        let rpc_addr = self.snapshot.rpc_addr.clone();
        let update_badge_ver = match &self.snapshot.update_state {
            core_model::UpdateState::Available(info) => Some(info.version.clone()),
            _ => None,
        };
        let page = self.active_page;
        let toast = self.toast.clone();
        let dark_mode = self.dark_mode;
        let glass_material = self.glass_material;
        let page_anim_seq = self.page_anim_seq;
        let toast_anim_seq = self.toast_anim_seq;
        let tokens = theme_glass::tokens(dark_mode, glass_material);
        let speed_dot_color = tokens.accent_start;
        let rpc_dot_color = if rpc_online {
            Hsla::from(rgb(0x22c55e))
        } else {
            cx.theme().danger
        };

        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(tokens.window_bg)
            .text_color(cx.theme().foreground)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.handle_dropped_paths(paths, cx);
            }))
            // Ambient drifting liquid light orbs behind the frosted panels
            .child(theme_glass::render_ambient_orbs(dark_mode, glass_material))
            // Floating Liquid Glass Shell
            .child(
                h_flex()
                    .relative()
                    .size_full()
                    .p_3()
                    .gap_3()
                    // Left Floating Glass Sidebar
                    .child(
                        v_flex()
                            .w(px(232.))
                            .h_full()
                            .flex_shrink_0()
                            .p_3()
                            .gap_1()
                            .rounded_2xl()
                            .border_1()
                            .border_color(tokens.border)
                            .bg(tokens.sidebar_bg)
                            .shadow(tokens.floating_shadows)
                            // Brand
                            .child(
                                h_flex()
                                    .px_2()
                                    .py_3()
                                    .mb_2()
                                    .gap_2p5()
                                    .items_center()
                                    .child(
                                        div()
                                            .rounded_xl()
                                            .overflow_hidden()
                                            .shadow(tokens.glow_shadow)
                                            .child(
                                                img(self.brand_icon.clone())
                                                    .w(px(36.))
                                                    .h(px(36.)),
                                            ),
                                    )
                                    .child(
                                        v_flex()
                                            .child(
                                                div()
                                                    .text_base()
                                                    .font_weight(FontWeight::BOLD)
                                                    .child("SwiftPull"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("Liquid Glass · Rust"),
                                            ),
                                    ),
                            )
                            // Nav items
                            .child(self.nav_item("nav-dl", Page::Downloads, IconName::Download, Some(active_count), cx))
                            .child(self.nav_item("nav-new", Page::NewTask, IconName::Plus, None, cx))
                            .child(self.nav_item("nav-netdisk", Page::Netdisk, IconName::Cloud, None, cx))
                            .child(self.nav_item("nav-media", Page::MediaHub, IconName::Film, None, cx))
                            .child(self.nav_item("nav-engines", Page::Engines, IconName::Server, None, cx))
                            .child(self.nav_item("nav-linkswift", Page::LinkSwift, IconName::Link, None, cx))
                            .child(self.nav_item("nav-stats", Page::Stats, IconName::Layers, None, cx))
                            .child(self.nav_item("nav-settings", Page::Settings, IconName::Settings, None, cx))
                            .child(div().flex_1())
                            // Sidebar Footer Frosted Status Well
                            .child(
                                theme_glass::glass_well(dark_mode, glass_material)
                                    .gap_1p5()
                                    .child(theme_glass::render_speed_sparkline(
                                        &speed_history,
                                        dark_mode,
                                        20.0,
                                    ))
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(theme_glass::render_pulse_dot(
                                                        "speed-dot",
                                                        speed_dot_color,
                                                        total_speed > 0,
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(cx.theme().muted_foreground)
                                                            .child("总速率"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(tokens.accent_start)
                                                    .child(format_speed(total_speed)),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(theme_glass::render_pulse_dot(
                                                        "rpc-dot",
                                                        rpc_dot_color,
                                                        rpc_online,
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(cx.theme().muted_foreground)
                                                            .child("RPC 桥接"),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rpc_dot_color)
                                                    .child(if rpc_online { "在线" } else { "离线" }),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .justify_between()
                                            .items_center()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .truncate()
                                                    .child(rpc_addr),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(format!("v{}", core_model::APP_VERSION)),
                                            ),
                                    )
                                    .when_some(update_badge_ver, |el, ver| {
                                        el.child(
                                            Button::new("sidebar-update-pill")
                                                .primary()
                                                .small()
                                                .icon(IconName::Download)
                                                .label(format!("发现新版本 v{ver}"))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.switch_page(Page::Settings, cx);
                                                })),
                                        )
                                    }),
                            )
                            // Theme + Material quick controls
                            .child(
                                h_flex()
                                    .pt_1()
                                    .gap_1()
                                    .justify_between()
                                    .child(
                                        Button::new("theme-toggle")
                                            .ghost()
                                            .small()
                                            .icon(if dark_mode {
                                                IconName::Sun
                                            } else {
                                                IconName::Moon
                                            })
                                            .label(if dark_mode { "浅色" } else { "深色" })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.toggle_theme(window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("glass-cycle")
                                            .ghost()
                                            .small()
                                            .label(glass_material.label())
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                let next = this.glass_material.next();
                                                this.set_glass_material(next, window, cx);
                                            })),
                                    ),
                            ),
                    )
                    // Right Main Glass Column
                    .child(
                        v_flex()
                            .flex_1()
                            .h_full()
                            .min_w_0()
                            .gap_3()
                            // Floating Glass Header Bar
                            .child(
                                h_flex()
                                    .px_5()
                                    .py_3p5()
                                    .rounded_2xl()
                                    .border_1()
                                    .border_color(tokens.border)
                                    .bg(tokens.card_bg)
                                    .shadow(tokens.card_shadows)
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        v_flex()
                                            .gap_0p5()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_lg()
                                                    .font_weight(FontWeight::BOLD)
                                                    .child(page.title()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .truncate()
                                                    .child(page.subtitle()),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_2p5()
                                            .items_center()
                                            .flex_shrink_0()
                                            .child(
                                                h_flex()
                                                    .px_3()
                                                    .py_1p5()
                                                    .gap_3()
                                                    .rounded_full()
                                                    .border_1()
                                                    .border_color(tokens.border)
                                                    .bg(tokens.well_bg)
                                                    .items_center()
                                                    .child(theme_glass::render_speed_sparkline(
                                                        &speed_history,
                                                        dark_mode,
                                                        18.0,
                                                    ))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(tokens.accent_start)
                                                            .child(format_speed(total_speed)),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(cx.theme().muted_foreground)
                                                            .child(format!(
                                                                "并行 {running_count}/{max_conc} · 排队 {queued_count}"
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                Button::new("btn-open-mini-widget")
                                                    .outline()
                                                    .small()
                                                    .icon(IconName::Sparkles)
                                                    .label("悬浮胶囊")
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.open_mini_widget(cx);
                                                    })),
                                            )
                                            .when_some(toast, |el, t| {
                                                el.child(
                                                    div()
                                                        .px_3p5()
                                                        .py_1p5()
                                                        .rounded_full()
                                                        .text_xs()
                                                        .flex_shrink_0()
                                                        .max_w(px(340.))
                                                        .truncate()
                                                        .border_1()
                                                        .border_color(if t.is_error {
                                                            cx.theme().danger.opacity(0.65)
                                                        } else {
                                                            tokens.border_active
                                                        })
                                                        .bg(if t.is_error {
                                                            cx.theme().danger.opacity(0.18)
                                                        } else {
                                                            tokens.accent_start.opacity(0.16)
                                                        })
                                                        .shadow(vec![BoxShadow {
                                                            color: Hsla::from(rgba(0xffffff2c)),
                                                            offset: point(px(0.), px(1.)),
                                                            blur_radius: px(1.),
                                                            spread_radius: px(0.),
                                                            inset: true,
                                                        }])
                                                        .with_spring(
                                                            SharedString::from(format!(
                                                                "toast-spring-{toast_anim_seq}"
                                                            )),
                                                            SpringAnimation::new(SpringConfig::new(
                                                                280.0, 22.0, 1.0,
                                                            ))
                                                            .to(px(0.0))
                                                            .from(px(-14.0)),
                                                            |e, dy| e.mt(dy),
                                                        )
                                                        .child(t.message),
                                                )
                                            }),
                                    ),
                            )
                            // Animated Page Content Area
                            .child(
                                div()
                                    .id(SharedString::from(format!("page-enter-{page_anim_seq}")))
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .with_animation(
                                        SharedString::from(format!("page-anim-{page_anim_seq}")),
                                        Animation::new(Duration::from_millis(220))
                                            .with_easing(ease_out_quint()),
                                        |el, t| {
                                            el.opacity(0.15 + 0.85 * t)
                                                .pt(px((1.0 - t) * 10.0))
                                        },
                                    )
                                    .child(match page {
                                        Page::Downloads => {
                                            views::downloads::render(self, cx).into_any_element()
                                        }
                                        Page::NewTask => {
                                            views::new_task::render(self, cx).into_any_element()
                                        }
                                        Page::Netdisk => {
                                            views::netdisk::render(self, cx).into_any_element()
                                        }
                                        Page::MediaHub => {
                                            views::media_hub::render(self, cx).into_any_element()
                                        }
                                        Page::Engines => {
                                            views::engines::render(self, cx).into_any_element()
                                        }
                                        Page::LinkSwift => {
                                            views::linkswift::render(self, cx).into_any_element()
                                        }
                                        Page::Stats => {
                                            views::stats::render(self, cx).into_any_element()
                                        }
                                        Page::Settings => {
                                            views::settings::render(self, cx).into_any_element()
                                        }
                                    }),
                            ),
                    ),
            )
    }
}

fn detect_gpui_image_format(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some(ImageFormat::Png)
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(ImageFormat::Jpeg)
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ImageFormat::Webp)
    } else if bytes.starts_with(b"GIF8") {
        Some(ImageFormat::Gif)
    } else {
        None
    }
}

fn find_windows_browser_exe(browser: TargetBrowser) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = match browser {
        TargetBrowser::Edge => vec![
            PathBuf::from(r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
            PathBuf::from(r"C:\Program Files\Microsoft\Edge\Application\msedge.exe"),
        ],
        TargetBrowser::Chrome => vec![
            PathBuf::from(r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
            PathBuf::from(r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe"),
        ],
    };
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        let base = PathBuf::from(local_app);
        match browser {
            TargetBrowser::Edge => {
                candidates.push(base.join(r"Microsoft\Edge\Application\msedge.exe"));
            }
            TargetBrowser::Chrome => {
                candidates.push(base.join(r"Google\Chrome\Application\chrome.exe"));
            }
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}
