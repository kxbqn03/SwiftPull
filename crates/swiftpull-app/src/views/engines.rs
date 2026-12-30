use crate::app::SwiftPullApp;
use crate::theme_glass;
use core_model::{BackendHealth, BackendKind, ManagedEngineStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;

pub fn render(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let health_map = app.snapshot.health.clone();
    let managed_map = app.snapshot.managed_engines.clone();
    let busy_one = app.engine_busy;
    let busy_all = app.all_engines_busy;
    let dark = app.dark_mode;
    let mat = app.glass_material;

    let find_health = |b: BackendKind| -> Option<BackendHealth> {
        health_map.iter().find(|h| h.backend == b).cloned()
    };
    let find_managed = |b: BackendKind| -> Option<ManagedEngineStatus> {
        managed_map.iter().find(|m| m.backend == b).cloned()
    };

    v_flex()
        .id("engines-scroll")
        .size_full()
        .overflow_y_scroll()
        .gap_3()
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .flex_wrap()
                .gap_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("支持内置无黑框托管 Aria2 / Motrix(兼容端口) / Gopeed，退出 SwiftPull 时自动清理子进程"),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("eng-start-all-managed")
                                .outline()
                                .small()
                                .loading(busy_all)
                                .icon(IconName::Zap)
                                .label("一键安装/启动全部内置")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.start_all_managed_engines_ui(window, cx);
                                })),
                        )
                        .child(
                            Button::new("eng-refresh")
                                .outline()
                                .small()
                                .icon(IconName::RefreshCw)
                                .label("测试全部连接")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.controller.refresh_health_async();
                                    this.notify_msg("正在探测全部引擎状态...", false, cx);
                                })),
                        )
                        .child(
                            Button::new("eng-save")
                                .primary()
                                .small()
                                .icon(IconName::Check)
                                .label("保存配置")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.save_engines_config(cx);
                                })),
                        ),
                ),
        )
        // Native Rust card
        .child(
            theme_glass::glass_card(dark, mat)
                .child(health_row("Native Rust 内置引擎", find_health(BackendKind::Native), cx)),
        )
        // Aria2 card
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(managed_health_row(
                    "Aria2 JSON-RPC",
                    BackendKind::Aria2,
                    find_health(BackendKind::Aria2),
                    find_managed(BackendKind::Aria2),
                    busy_one,
                    busy_all,
                    cx,
                ))
                .child(
                    h_flex()
                        .gap_3()
                        .child(labeled("RPC URL", Input::new(&app.aria2_url_input), cx))
                        .child(labeled("RPC Secret", Input::new(&app.aria2_secret_input), cx)),
                ),
        )
        // Motrix card
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(managed_health_row(
                    "Motrix (Aria2 兼容)",
                    BackendKind::Motrix,
                    find_health(BackendKind::Motrix),
                    find_managed(BackendKind::Motrix),
                    busy_one,
                    busy_all,
                    cx,
                ))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("内置托管复用 aria2c 引擎提供 16800 兼容端口，无需安装 Electron 桌面端"),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(labeled("RPC URL (默认 16800)", Input::new(&app.motrix_url_input), cx))
                        .child(labeled("RPC Secret", Input::new(&app.motrix_secret_input), cx)),
                ),
        )
        // Gopeed card
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(managed_health_row(
                    "Gopeed REST API",
                    BackendKind::Gopeed,
                    find_health(BackendKind::Gopeed),
                    find_managed(BackendKind::Gopeed),
                    busy_one,
                    busy_all,
                    cx,
                ))
                .child(
                    h_flex()
                        .gap_3()
                        .child(labeled("Base URL (默认 9999)", Input::new(&app.gopeed_url_input), cx))
                        .child(labeled("API Token", Input::new(&app.gopeed_token_input), cx)),
                ),
        )
        // IDM card
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(health_row("IDM (Internet Download Manager)", find_health(BackendKind::Idm), cx))
                .child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(labeled("IDMan.exe 路径", Input::new(&app.idm_exe_input), cx))
                        .child(
                            Button::new("idm-detect")
                                .outline()
                                .small()
                                .icon(IconName::Search)
                                .label("自动检测")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if let Some(p) = engine_adapters::discover_idm_exe() {
                                        let s = p.to_string_lossy().into_owned();
                                        this.idm_exe_input
                                            .update(cx, |inp, cx| inp.set_value(s.clone(), window, cx));
                                        this.notify_msg(format!("已检测到: {s}"), false, cx);
                                    } else {
                                        this.notify_msg("未检测到本地 IDMan.exe，仍可使用 .ef2 导出模式", true, cx);
                                    }
                                })),
                        ),
                )
                .child(labeled(".ef2 导出目录（用于携带网盘 Cookie/Referer 导入 IDM）", Input::new(&app.idm_ef2_dir_input), cx))
                .child(
                    Switch::new("idm-ef2-switch")
                        .label("任务包含自定义请求头时自动导出 .ef2 文件（推荐）")
                        .checked(app.idm_prefer_ef2)
                        .on_change(cx.listener(|this, val, _, cx| {
                            this.idm_prefer_ef2 = *val;
                            cx.notify();
                        })),
                ),
        )
}

fn managed_health_row(
    title: &'static str,
    backend: BackendKind,
    health: Option<BackendHealth>,
    managed: Option<ManagedEngineStatus>,
    busy_one: Option<BackendKind>,
    busy_all: bool,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let online = health.as_ref().is_some_and(|h| h.online);
    let dot_color = if online {
        Hsla::from(rgb(0x22c55e))
    } else {
        cx.theme().danger
    };
    let (badge, msg) = match health {
        Some(h) if h.online => (Tag::success().child("在线"), h.message),
        Some(h) => (Tag::danger().child("未连接"), h.message),
        None => (Tag::secondary().child("待检测"), "点击「测试全部连接」刷新".to_string()),
    };
    let installed = managed.as_ref().is_some_and(|m| m.installed);
    let running = managed.as_ref().is_some_and(|m| m.running);
    let managed_tag = if running {
        Tag::info().outline().child("内置运行中")
    } else if installed {
        Tag::secondary().outline().child("已安装内置")
    } else {
        Tag::warning().outline().child("未安装内置")
    };
    let is_loading = busy_one == Some(backend) || (busy_all && !running);

    let action_btn = if running {
        Button::new(SharedString::from(format!("mgr-stop-{}", backend.short_label())))
            .outline()
            .small()
            .icon(IconName::Pause)
            .label("停止内置")
            .on_click(cx.listener(move |this, _, _, cx| {
                this.stop_managed_engine_ui(backend, cx);
            }))
    } else {
        Button::new(SharedString::from(format!("mgr-start-{}", backend.short_label())))
            .outline()
            .small()
            .loading(is_loading)
            .icon(if installed {
                IconName::Play
            } else {
                IconName::Download
            })
            .label(if installed {
                "启动内置"
            } else {
                "一键安装并启动内置"
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.start_managed_engine_ui(backend, window, cx);
            }))
    };

    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .flex_wrap()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(theme_glass::render_pulse_dot(
                    SharedString::from(format!("eng-dot-{}", backend.short_label())),
                    dot_color,
                    online,
                ))
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(badge)
                .child(managed_tag),
        )
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .max_w(px(280.))
                        .truncate()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(msg),
                )
                .child(action_btn),
        )
}

fn health_row(title: &'static str, health: Option<BackendHealth>, cx: &App) -> impl IntoElement {
    let online = health.as_ref().is_some_and(|h| h.online);
    let dot_color = if online {
        Hsla::from(rgb(0x22c55e))
    } else {
        cx.theme().danger
    };
    let (badge, msg) = match health {
        Some(h) if h.online => (Tag::success().child("在线"), h.message),
        Some(h) => (Tag::danger().child("未连接"), h.message),
        None => (Tag::secondary().child("待检测"), "点击「测试全部连接」刷新".to_string()),
    };
    h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(theme_glass::render_pulse_dot(
                    SharedString::from(format!("hdot-{title}")),
                    dot_color,
                    online,
                ))
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(badge),
        )
        .child(
            div()
                .max_w(px(360.))
                .truncate()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(msg),
        )
}

fn labeled(label: &'static str, el: impl IntoElement, cx: &App) -> impl IntoElement {
    v_flex()
        .flex_1()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(el)
}
