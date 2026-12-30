use crate::app::SwiftPullApp;
use crate::theme_glass;
use core_model::{APP_VERSION, GlassMaterial, UpdateState, format_bytes};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub fn render(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let dark = app.dark_mode;
    let mat = app.glass_material;
    let update_state = app.snapshot.update_state.clone();
    let is_checking = matches!(update_state, UpdateState::Checking);
    let is_busy_update = matches!(
        update_state,
        UpdateState::Downloading { .. } | UpdateState::Applying { .. }
    );
    let available_info = match &update_state {
        UpdateState::Available(info) => Some(info.clone()),
        _ => None,
    };
    let update_tag = match &update_state {
        UpdateState::Idle => Tag::secondary().child(format!("当前 v{APP_VERSION}")),
        UpdateState::Checking => Tag::info().child("正在检测..."),
        UpdateState::UpToDate { current_version } => {
            Tag::success().child(format!("已是最新版 v{current_version}"))
        }
        UpdateState::Available(info) => Tag::primary().child(format!("发现新版本 v{}", info.version)),
        UpdateState::Downloading {
            version,
            downloaded_bytes,
            total_bytes,
        } => {
            let pct = match total_bytes {
                Some(t) if *t > 0 => format!(" ({:.0}%)", (*downloaded_bytes as f64 / *t as f64) * 100.0),
                _ => format!(" ({})", format_bytes(*downloaded_bytes)),
            };
            Tag::info().child(format!("下载 v{version}{pct}"))
        }
        UpdateState::Applying { version } => Tag::warning().child(format!("正在应用 v{version}...")),
        UpdateState::Error(_) => Tag::danger().child("检测/更新失败"),
    };
    let update_err = match &update_state {
        UpdateState::Error(msg) => Some(msg.clone()),
        _ => None,
    };

    v_flex()
        .id("settings-scroll")
        .size_full()
        .overflow_y_scroll()
        .gap_4()
        // Online Auto-Updater Card
        .child(
            theme_glass::glass_card(dark, mat)
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("软件在线更新（GitHub Releases）"),
                                )
                                .child(update_tag),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(
                                    Button::new("upd-check")
                                        .outline()
                                        .small()
                                        .loading(is_checking)
                                        .icon(IconName::RefreshCw)
                                        .label("检查更新")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.check_updates_ui(cx);
                                        })),
                                )
                                .when(available_info.is_some() && !is_busy_update, |el| {
                                    el.child(
                                        Button::new("upd-apply")
                                            .primary()
                                            .small()
                                            .icon(IconName::Download)
                                            .label("立即下载并更新")
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.apply_update_ui(cx);
                                            })),
                                    )
                                }),
                        ),
                )
                .child(
                    Switch::new("cfg-auto-update")
                        .label("启动时自动检测 GitHub 新版本（支持 SHA-256 校验与静默覆盖重启）")
                        .checked(app.cfg_auto_update)
                        .on_change(cx.listener(|this, val, _, cx| {
                            this.cfg_auto_update = *val;
                            cx.notify();
                        })),
                )
                .when_some(available_info, |el, info| {
                    let preview: String = info.notes.lines().take(5).collect::<Vec<_>>().join("\n");
                    el.child(
                        theme_glass::glass_well(dark, mat)
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!(
                                        "新版本 v{} · 附件: {}",
                                        info.version, info.asset_name
                                    )),
                            )
                            .when(!preview.trim().is_empty(), |w| {
                                w.child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(preview),
                                )
                            }),
                    )
                })
                .when_some(update_err, |el, msg| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().danger)
                            .child(msg),
                    )
                }),
        )
        // Smart Orchestration & Queue Policy Card
        .child(
            theme_glass::glass_card(dark, mat)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("智能调度与队列策略"),
                )
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            Switch::new("cfg-smart-routing")
                                .label("智能引擎自动路由（BT/磁力/FTP → Aria2；网盘 → 64-128T 直连；GitHub → 双路竞速）")
                                .checked(app.cfg_smart_routing)
                                .on_change(cx.listener(|this, val, _, cx| {
                                    this.cfg_smart_routing = *val;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Switch::new("cfg-auto-categorize")
                                .label("按文件类型自动分类归档（软件安装 / 视频影音 / 音频音乐 / 压缩归档 / 系统镜像 / BT种子）")
                                .checked(app.cfg_auto_categorize)
                                .on_change(cx.listener(|this, val, _, cx| {
                                    this.cfg_auto_categorize = *val;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Switch::new("cfg-auto-failover")
                                .label("下载失败自动切换备用引擎（故障自愈：Native ↔ Aria2）")
                                .checked(app.cfg_auto_failover)
                                .on_change(cx.listener(|this, val, _, cx| {
                                    this.cfg_auto_failover = *val;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .flex_wrap()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("最大并行下载任务数："),
                        )
                        .child(
                            theme_glass::glass_pill_bar(dark, mat).children(
                                [1usize, 2, 3, 5, 8].into_iter().map(|c| {
                                    let active = app.snapshot.config.max_concurrent_tasks == c;
                                    Button::new(SharedString::from(format!("cfg-conc-{c}")))
                                        .small()
                                        .when(active, |b| b.primary())
                                        .when(!active, |b| b.ghost())
                                        .label(format!("{c} 个"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.cfg_concurrent_input.update(cx, |s, cx| {
                                                s.set_value(c.to_string(), window, cx);
                                            });
                                            let _ = this.controller.set_max_concurrent(c);
                                            this.snapshot = this.controller.snapshot();
                                            cx.notify();
                                        }))
                                }),
                            ),
                        ),
                ),
        )
        // Appearance & Liquid Glass Material
        .child(
            theme_glass::glass_card(dark, mat)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("外观与液态玻璃材质"),
                )
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .flex_wrap()
                        .gap_3()
                        .child(
                            v_flex()
                                .gap_1p5()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("窗口玻璃材质（实时调用 Windows DWM 渲染）"),
                                )
                                .child(
                                    theme_glass::glass_pill_bar(dark, mat).children(
                                        GlassMaterial::ALL.into_iter().map(|m| {
                                            let active = m == mat;
                                            Button::new(SharedString::from(format!(
                                                "mat-{}",
                                                m.label()
                                            )))
                                            .small()
                                            .when(active, |b| b.primary())
                                            .when(!active, |b| b.ghost())
                                            .label(m.label())
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.set_glass_material(m, window, cx);
                                            }))
                                        }),
                                    ),
                                ),
                        )
                        .child(
                            Button::new("cfg-theme")
                                .outline()
                                .icon(if dark {
                                    IconName::Sun
                                } else {
                                    IconName::Moon
                                })
                                .label(if dark {
                                    "切换为浅色主题"
                                } else {
                                    "切换为深色主题"
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_theme(window, cx);
                                })),
                        ),
                ),
        )
        // General download settings
        .child(
            theme_glass::glass_card(dark, mat)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("下载默认参数"),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(labeled("默认保存目录", Input::new(&app.cfg_save_dir_input), cx))
                        .child(
                            Button::new("cfg-pick-dir")
                                .outline()
                                .icon(IconName::FolderOpen)
                                .label("浏览")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                        this.cfg_save_dir_input.update(cx, |s, cx| {
                                            s.set_value(
                                                dir.to_string_lossy().into_owned(),
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .items_end()
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("默认分片线程数 (1-128)"),
                                )
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .child(div().flex_1().child(Input::new(&app.cfg_threads_input)))
                                        .children([16u8, 32, 64, 128].into_iter().map(|t| {
                                            Button::new(SharedString::from(format!("cfg-thr-{t}")))
                                                .outline()
                                                .small()
                                                .label(format!("{t}"))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.cfg_threads_input.update(cx, |s, cx| {
                                                        s.set_value(t.to_string(), window, cx);
                                                    });
                                                    this.selected_threads = t;
                                                    cx.notify();
                                                }))
                                        })),
                                ),
                        )
                        .child(labeled("最大并发任务数", Input::new(&app.cfg_concurrent_input), cx))
                        .child(labeled("全局限速 KB/s (0=不限)", Input::new(&app.cfg_speed_limit_input), cx)),
                ),
        )
        // Network & Mirrors
        .child(
            theme_glass::glass_card(dark, mat)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("代理与 GitHub 镜像加速"),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(labeled("HTTP / SOCKS5 代理地址", Input::new(&app.cfg_proxy_input), cx))
                        .child(
                            Button::new("cfg-fill-7890")
                                .outline()
                                .small()
                                .label("填入 127.0.0.1:7890")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.cfg_proxy_input.update(cx, |s, cx| {
                                        s.set_value("http://127.0.0.1:7890", window, cx);
                                    });
                                })),
                        ),
                )
                .child(labeled("GitHub Release 镜像前缀（逗号分隔）", Input::new(&app.cfg_github_mirrors_input), cx)),
        )
        // RPC Server
        .child(
            theme_glass::glass_card(dark, mat)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("本地 RPC 接收服务"),
                )
                .child(
                    Switch::new("cfg-rpc-enable")
                        .label("启用本地 RPC 桥接服务（用于接收 LinkSwift 推送）")
                        .checked(app.cfg_rpc_enabled)
                        .on_change(cx.listener(|this, val, _, cx| {
                            this.cfg_rpc_enabled = *val;
                            cx.notify();
                        })),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(labeled("监听地址", Input::new(&app.cfg_rpc_host_input), cx))
                        .child(labeled("端口", Input::new(&app.cfg_rpc_port_input), cx))
                        .child(labeled("RPC 密钥（可选）", Input::new(&app.cfg_rpc_secret_input), cx)),
                ),
        )
        .child(
            h_flex()
                .justify_end()
                .items_center()
                .child(
                    Button::new("cfg-save")
                        .primary()
                        .icon(IconName::Check)
                        .label("保存全部设置")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.save_general_settings(cx);
                        })),
                ),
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
