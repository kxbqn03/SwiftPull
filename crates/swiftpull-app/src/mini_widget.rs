use crate::theme_glass;
use crate::tray_win;
use app_service::{AppController, AppSnapshot};
use core_model::{
    DownloadRequest, GlassMaterial, TaskStatus, format_bytes, format_eta, format_speed,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn reveal_in_explorer(final_path: &Path, save_dir: &Path) {
    #[cfg(target_os = "windows")]
    {
        if final_path.exists() {
            let arg = format!("/select,{}", final_path.to_string_lossy());
            let _ = std::process::Command::new("explorer").arg(arg).spawn();
        } else {
            let _ = std::process::Command::new("explorer").arg(save_dir).spawn();
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (final_path, save_dir);
    }
}

fn launch_downloaded_file(final_path: &Path) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        if final_path.exists() {
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", &final_path.to_string_lossy()])
                .creation_flags(0x0800_0000)
                .spawn();
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = final_path;
    }
}

pub struct MiniWidgetView {
    controller: Arc<AppController>,
    snapshot: AppSnapshot,
    brand_icon: Arc<Image>,
    open_flag: Arc<AtomicBool>,
    idle_since: Option<Instant>,
}

impl Drop for MiniWidgetView {
    fn drop(&mut self) {
        self.open_flag.store(false, Ordering::SeqCst);
    }
}

impl MiniWidgetView {
    pub fn new(
        controller: Arc<AppController>,
        open_flag: Arc<AtomicBool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        open_flag.store(true, Ordering::SeqCst);
        let snapshot = controller.snapshot();
        let brand_icon = Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../assets/icon-128.png").to_vec(),
        ));
        let ctrl = controller.clone();
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
            tray_win::pin_mini_window_topmost();

            let mut last_ver = 0u64;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let ver = ctrl.snapshot_version();
                let res = this.update_in(cx, |v, window, cx| {
                    let mut dirty = false;
                    if ver != last_ver {
                        last_ver = ver;
                        v.snapshot = ctrl.snapshot();
                        dirty = true;
                    }
                    let auto_hide = v.snapshot.config.mini_auto_hide_on_idle;
                    let hide_secs = v.snapshot.config.mini_auto_hide_secs.clamp(2, 120);
                    let active = v.snapshot.active_count();
                    if active > 0 || !auto_hide {
                        if v.idle_since.is_some() {
                            v.idle_since = None;
                            dirty = true;
                        }
                    } else {
                        let started = *v.idle_since.get_or_insert_with(Instant::now);
                        dirty = true;
                        if started.elapsed() >= Duration::from_secs(hide_secs) {
                            v.open_flag.store(false, Ordering::SeqCst);
                            window.remove_window();
                            return false;
                        }
                    }
                    if dirty {
                        cx.notify();
                    }
                    true
                });
                match res {
                    Ok(true) => {}
                    _ => break,
                }
            }
        })
        .detach();

        Self {
            controller,
            snapshot,
            brand_icon,
            open_flag,
            idle_since: None,
        }
    }

    fn toggle_auto_hide(&mut self, cx: &mut Context<Self>) {
        let mut cfg = self.controller.config();
        cfg.mini_auto_hide_on_idle = !cfg.mini_auto_hide_on_idle;
        let _ = self.controller.save_config(cfg);
        self.snapshot = self.controller.snapshot();
        if !self.snapshot.config.mini_auto_hide_on_idle {
            self.idle_since = None;
        }
        cx.notify();
    }
}

impl Render for MiniWidgetView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.snapshot.config.dark_mode;
        let mat = GlassMaterial::LiquidGlass;
        let tokens = theme_glass::tokens(dark, mat);
        let speed = self.snapshot.total_speed_bps();
        let running = self.snapshot.running_count();
        let queued = self.snapshot.queued_count();
        let active_total = running + queued;
        let auto_hide = self.snapshot.config.mini_auto_hide_on_idle;
        let hide_secs = self.snapshot.config.mini_auto_hide_secs.clamp(2, 120);

        let active_task = self
            .snapshot
            .tasks
            .iter()
            .find(|t| {
                matches!(
                    t.status,
                    TaskStatus::Downloading | TaskStatus::Probing | TaskStatus::Verifying
                )
            })
            .or_else(|| {
                self.snapshot
                    .tasks
                    .iter()
                    .find(|t| t.status == TaskStatus::Queued)
            });
        let latest_completed = self
            .snapshot
            .tasks
            .iter()
            .find(|t| t.status == TaskStatus::Completed);

        let countdown_secs = self
            .idle_since
            .map(|since| hide_secs.saturating_sub(since.elapsed().as_secs()));

        v_flex()
            .id("mini-widget-root")
            .size_full()
            .px_3()
            .py_2p5()
            .gap_2()
            .rounded_2xl()
            .border_1()
            .border_color(tokens.border_active)
            .bg(tokens.sidebar_bg)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                let cfg = this.controller.config();
                for path in paths.paths() {
                    let s = path.to_string_lossy().into_owned();
                    if core_model::is_torrent_target(&s) || core_model::is_metalink_target(&s) {
                        let req = DownloadRequest::new(s, cfg.default_save_dir.clone());
                        let _ = this.controller.submit_task(req);
                    }
                }
                this.idle_since = None;
                this.snapshot = this.controller.snapshot();
                cx.notify();
            }))
            // Top Draggable Header Bar
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .cursor_grab()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.start_window_move();
                    })
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .min_w_0()
                            .flex_1()
                            .child(
                                img(self.brand_icon.clone())
                                    .w(px(22.))
                                    .h(px(22.))
                                    .rounded_md()
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(if active_total > 0 {
                                        "SwiftPull 极速下载"
                                    } else {
                                        "SwiftPull 下载完成"
                                    }),
                            )
                            .child(if active_total > 0 {
                                Tag::info().outline().child(format!("{running}进行/{queued}排队"))
                            } else {
                                Tag::success().outline().child("队列已空")
                            }),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .flex_shrink_0()
                            .child(
                                Button::new("mini-pin-toggle")
                                    .ghost()
                                    .xsmall()
                                    .label(if auto_hide {
                                        format!("{hide_secs}s关闭")
                                    } else {
                                        "常驻".to_string()
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_auto_hide(cx);
                                    })),
                            )
                            .child(
                                Button::new("mini-open-main")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Maximize)
                                    .on_click(|_, _, _| {
                                        tray_win::restore_main_window();
                                    }),
                            )
                            .child(
                                Button::new("mini-close")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Close)
                                    .on_click(cx.listener(|this, _, window, _| {
                                        this.open_flag.store(false, Ordering::SeqCst);
                                        window.remove_window();
                                    })),
                            ),
                    ),
            )
            // Body: Active Task Progress OR Completion + Reveal File Buttons
            .child(if let Some(t) = active_task {
                let ratio = t.progress_ratio().clamp(0.0, 1.0);
                let pct = (ratio * 100.0) as u32;
                let probing = t.status == TaskStatus::Probing
                    || (t.total_bytes.is_none() && t.downloaded_bytes == 0);
                let size_str = match t.total_bytes {
                    Some(tot) if tot > 0 => {
                        format!("{} / {}", format_bytes(t.downloaded_bytes), format_bytes(tot))
                    }
                    _ => format_bytes(t.downloaded_bytes),
                };
                let fp = t.final_path();
                let sd = t.save_dir.clone();
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .flex_1()
                                    .min_w_0()
                                    .child(t.filename.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(tokens.accent_start)
                                    .flex_shrink_0()
                                    .child(format_speed(speed.max(t.speed_bps))),
                            ),
                    )
                    .child(theme_glass::render_liquid_progress(
                        "mini-prog",
                        (ratio * 100.0) as f32,
                        t.status,
                        probing,
                        dark,
                    ))
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .child(format!(
                                        "{pct}% · {size_str} · 剩余 {}",
                                        format_eta(t.eta_secs)
                                    )),
                            )
                            .child(
                                Button::new("mini-open-dir-active")
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::FolderOpen)
                                    .label("打开目录")
                                    .on_click(move |_, _, _| {
                                        reveal_in_explorer(&fp, &sd);
                                    }),
                            ),
                    )
                    .into_any_element()
            } else {
                let done_name = latest_completed
                    .map(|t| t.filename.clone())
                    .unwrap_or_else(|| "当前无进行中任务".to_string());
                let fp = latest_completed
                    .map(|t| t.final_path())
                    .unwrap_or_else(|| self.snapshot.config.default_save_dir.clone());
                let sd = latest_completed
                    .map(|t| t.save_dir.clone())
                    .unwrap_or_else(|| self.snapshot.config.default_save_dir.clone());
                let fp_open = fp.clone();
                let has_file = latest_completed.is_some();
                let status_hint = if auto_hide {
                    match countdown_secs {
                        Some(s) => format!("{} 秒后自动关闭（点右上角「常驻」可固定）", s.max(1)),
                        None => format!("{hide_secs} 秒后自动关闭"),
                    }
                } else {
                    "已设为常驻不自动关闭（可随时拖动）".to_string()
                };
                v_flex()
                    .w_full()
                    .gap_1p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(Hsla::from(rgb(0x4ade80)))
                            .truncate()
                            .child(format!("已完成: {done_name}")),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .truncate()
                                    .flex_1()
                                    .min_w_0()
                                    .child(status_hint),
                            )
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .flex_shrink_0()
                                    .child(
                                        Button::new("mini-reveal-file")
                                            .primary()
                                            .xsmall()
                                            .icon(IconName::FolderOpen)
                                            .label("打开位置")
                                            .on_click(move |_, _, _| {
                                                reveal_in_explorer(&fp, &sd);
                                            }),
                                    )
                                    .when(has_file, |el| {
                                        el.child(
                                            Button::new("mini-launch-file")
                                                .outline()
                                                .xsmall()
                                                .label("打开文件")
                                                .on_click(move |_, _, _| {
                                                    launch_downloaded_file(&fp_open);
                                                }),
                                        )
                                    }),
                            ),
                    )
                    .into_any_element()
            })
    }
}
