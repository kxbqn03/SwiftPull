use crate::theme_glass;
use crate::views;
use app_service::{AppController, AppSnapshot};
use core_model::{
    AppConfig, BackendKind, DownloadRequest, GlassMaterial, NetdiskEntry, ResolvedFile,
    ShareFileItem, ShareParseResult, SourceOrigin, TaskId, TaskStatus, format_speed,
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
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Downloads,
    NewTask,
    Netdisk,
    Engines,
    LinkSwift,
    Settings,
}

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::Downloads => "下载任务",
            Page::NewTask => "新建与智能解析",
            Page::Netdisk => "网盘解析中心",
            Page::Engines => "外部引擎管理",
            Page::LinkSwift => "LinkSwift 接入中心",
            Page::Settings => "系统设置",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Page::Downloads => "支持 HTTP/HTTPS、BT 种子 / 磁力、Metalink、FTP/SFTP、迅雷链接与五大网盘全协议下载",
            Page::NewTask => "支持直链、magnet: 磁力、.torrent 种子、Metalink、FTP/SFTP、thunder://、GitHub 加速与 LinkSwift 命令",
            Page::Netdisk => "支持免登录解析 123云盘 / 夸克 / 天翼 / 蓝奏云 / 百度 分享链接，也可导入自有 Cookie 浏览网盘",
            Page::Engines => "统一管理与调度 Aria2 / Motrix / Gopeed / IDM 外部下载器",
            Page::LinkSwift => "内置兼容 Aria2 JSON-RPC、Gopeed REST 与 LinkSwift IDM 桥接协议",
            Page::Settings => "配置默认目录、并发线程、代理加速、限速与 RPC 服务",
        }
    }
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
    pub task_filter: TaskFilter,
    pub netdisk_tab: NetdiskTab,
    pub toast: Option<Toast>,
    pub dark_mode: bool,
    pub glass_material: GlassMaterial,
    pub brand_icon: Arc<Image>,
    pub page_anim_seq: u64,
    pub toast_anim_seq: u64,

    // Downloads view inputs
    pub search_input: Entity<InputState>,
    pub omni_input: Entity<InputState>,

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
    pub cfg_rpc_enabled: bool,
    pub cfg_auto_update: bool,
    pub cfg_smart_routing: bool,
    pub cfg_auto_categorize: bool,
    pub cfg_auto_failover: bool,

    _subscriptions: Vec<Subscription>,
}

impl SwiftPullApp {
    pub fn new(
        controller: Arc<AppController>,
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

        let search_sub = cx.observe(&search_input, |_, _, cx| cx.notify());

        // Start 250ms polling task on GPUI's executor to sync AppSnapshot from the Tokio controller.
        let ctrl_poll = controller.clone();
        cx.spawn(async move |this, cx| {
            let mut last_ver = 0u64;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let cur_ver = ctrl_poll.snapshot_version();
                let updated = this.update(cx, |app, cx| {
                    let mut dirty = false;
                    if cur_ver != last_ver {
                        last_ver = cur_ver;
                        app.snapshot = ctrl_poll.snapshot();
                        dirty = true;
                    }
                    if let Some(t) = &app.toast {
                        if Instant::now() >= t.expires_at {
                            app.toast = None;
                            dirty = true;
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
            Some("engines") => Page::Engines,
            Some("linkswift") => Page::LinkSwift,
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
            cfg_rpc_enabled: cfg.rpc_enabled,
            cfg_auto_update: cfg.auto_check_updates,
            cfg_smart_routing: cfg.smart_routing,
            cfg_auto_categorize: cfg.auto_categorize,
            cfg_auto_failover: cfg.auto_failover,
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
        let _ = self.controller.remove_task(&id, false);
        self.snapshot = self.controller.snapshot();
        self.notify_msg("任务已移除（保留本地文件）", false, cx);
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
                            .child(self.nav_item("nav-engines", Page::Engines, IconName::Server, None, cx))
                            .child(self.nav_item("nav-linkswift", Page::LinkSwift, IconName::Link, None, cx))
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
                                        Page::Engines => {
                                            views::engines::render(self, cx).into_any_element()
                                        }
                                        Page::LinkSwift => {
                                            views::linkswift::render(self, cx).into_any_element()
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
