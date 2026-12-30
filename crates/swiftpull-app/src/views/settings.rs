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
        // Startup, Background Tray & Top-Right Mini Download Popup
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("开机自启、默认挂后台与右上角下载浮窗"),
                        )
                        .child(
                            Button::new("cfg-preview-mini")
                                .outline()
                                .small()
                                .icon(IconName::Maximize)
                                .label("预览右上角小窗")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_mini_widget_ex(cx);
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            Switch::new("cfg-autolaunch-top")
                                .label("开机自动启动 SwiftPull（写入 Windows 启动项，开机静默挂后台）")
                                .checked(app.cfg_auto_launch)
                                .on_change(cx.listener(|this, v, _, cx| {
                                    this.cfg_auto_launch = *v;
                                    this.save_general_settings(cx);
                                })),
                        )
                        .child(
                            Switch::new("cfg-start-minimized")
                                .label("启动时默认静默挂后台（直接隐藏至系统托盘，不弹出大窗口）")
                                .checked(app.cfg_start_minimized)
                                .on_change(cx.listener(|this, v, _, cx| {
                                    this.cfg_start_minimized = *v;
                                    this.save_general_settings(cx);
                                })),
                        )
                        .child(
                            Switch::new("cfg-tray-top")
                                .label("关闭窗口最小化到托盘（保持后台常驻接管浏览器下载）")
                                .checked(app.cfg_minimize_to_tray)
                                .on_change(cx.listener(|this, v, _, cx| {
                                    this.cfg_minimize_to_tray = *v;
                                    this.save_general_settings(cx);
                                })),
                        )
                        .child(
                            Switch::new("cfg-popup-mini")
                                .label("浏览器点下载时弹出右上角可拖动小窗（不弹主窗，支持一键定位下载文件）")
                                .checked(app.cfg_popup_mini_on_incoming)
                                .on_change(cx.listener(|this, v, _, cx| {
                                    this.cfg_popup_mini_on_incoming = *v;
                                    this.save_general_settings(cx);
                                })),
                        )
                        .child(
                            Switch::new("cfg-mini-autohide")
                                .label("右上角小窗在下载完成 / 队列为空后自动关闭（关闭此项则常驻桌面，也可在小窗顶部随时切换）")
                                .checked(app.snapshot.config.mini_auto_hide_on_idle)
                                .on_change(cx.listener(|this, v, _, cx| {
                                    this.cfg_mini_auto_hide = *v;
                                    this.save_general_settings(cx);
                                })),
                        )
                        .child(
                            Switch::new("cfg-delete-with-files")
                                .label("删除下载记录时默认同时删除本地已下载文件（含临时 .swp / .aria2 / .part 与 BT 目录）")
                                .checked(app.delete_with_files)
                                .on_change(cx.listener(|this, v, _, cx| {
                                    this.delete_with_files = *v;
                                    let mut cfg = this.controller.config();
                                    cfg.delete_files_on_remove = *v;
                                    let _ = this.controller.save_config(cfg);
                                    this.snapshot = this.controller.snapshot();
                                    cx.notify();
                                })),
                        ),
                )
                .when(app.snapshot.config.mini_auto_hide_on_idle, |el| {
                    let cur_secs = app.snapshot.config.mini_auto_hide_secs;
                    el.child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .flex_wrap()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("队列完成后小窗自动关闭延迟："),
                            )
                            .child(
                                theme_glass::glass_pill_bar(dark, mat).children(
                                    [3u64, 5, 10, 30].into_iter().map(|sec| {
                                        let active = cur_secs == sec;
                                        Button::new(SharedString::from(format!("cfg-hide-sec-{sec}")))
                                            .small()
                                            .when(active, |b| b.primary())
                                            .when(!active, |b| b.ghost())
                                            .label(format!("{sec} 秒"))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let mut cfg = this.controller.config();
                                                cfg.mini_auto_hide_secs = sec;
                                                let _ = this.controller.save_config(cfg);
                                                this.snapshot = this.controller.snapshot();
                                                this.notify_msg(
                                                    format!("已设置小窗在队列清空 {sec} 秒后自动关闭"),
                                                    false,
                                                    cx,
                                                );
                                            }))
                                    }),
                                ),
                            ),
                    )
                }),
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
                                    let target = this.cfg_save_dir_input.clone();
                                    this.pick_folder_into_input(
                                        target,
                                        "选择默认保存目录",
                                        window,
                                        cx,
                                    );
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
                .child(labeled("GitHub Release 镜像前缀（逗号分隔）", Input::new(&app.cfg_github_mirrors_input), cx))
                .child(labeled("本地出站网卡绑定 IP（可选，留空自动）", Input::new(&app.cfg_bind_iface_input), cx)),
        )
        // Desktop Integration, Wake Lock, Game Mode, Tracker Sync & Post-Completion Automation
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("桌面自动化、游戏降速、SSD 缓存与 100+ Tracker"),
                        )
                        .child(
                            Button::new("cfg-sync-trackers")
                                .outline()
                                .small()
                                .loading(app.tracker_syncing)
                                .icon(IconName::RefreshCw)
                                .label(format!(
                                    "同步 100+ 公共 Tracker（已缓存 {}）",
                                    app.snapshot.config.cached_trackers.len()
                                ))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.sync_trackers_ui(window, cx);
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_4()
                        .flex_wrap()
                        .child(
                            Switch::new("cfg-wakelock")
                                .label("下载防休眠 (WakeLock)")
                                .checked(app.cfg_prevent_sleep)
                                .on_change(cx.listener(|this, v, _, cx| {
                                    this.cfg_prevent_sleep = *v;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Switch::new("cfg-clip-mon")
                                .label("剪贴板智能监听")
                                .checked(app.cfg_clipboard_monitor)
                                .on_change(cx.listener(|this, v, _, cx| {
                                    this.cfg_clipboard_monitor = *v;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Switch::new("cfg-gamemode")
                                .label("全屏游戏自动降速")
                                .checked(app.cfg_auto_game_mode)
                                .on_change(cx.listener(|this, v, _, cx| {
                                    this.cfg_auto_game_mode = *v;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Switch::new("cfg-unzip")
                                .label("自动解压 .zip")
                                .checked(app.cfg_auto_extract)
                                .on_change(cx.listener(|this, v, _, cx| {
                                    this.cfg_auto_extract = *v;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Switch::new("cfg-del-zip")
                                .label("解压后删原包")
                                .checked(app.cfg_delete_archive)
                                .on_change(cx.listener(|this, v, _, cx| {
                                    this.cfg_delete_archive = *v;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(labeled("高速 SSD 临时缓存目录（可选，下完自动移至保存目录）", Input::new(&app.cfg_staging_dir_input), cx))
                        .child(
                            Button::new("cfg-pick-staging")
                                .outline()
                                .icon(IconName::FolderOpen)
                                .label("浏览")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let target = this.cfg_staging_dir_input.clone();
                                    this.pick_folder_into_input(target, "选择 SSD 临时缓存目录", window, cx);
                                })),
                        )
                        .child(labeled("游戏模式限速 KB/s", Input::new(&app.cfg_game_limit_input), cx)),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("全部下载完成后动作:"),
                        )
                        .children(core_model::PostQueueAction::ALL.into_iter().map(|act| {
                            let active = app.cfg_post_queue_action == act;
                            Button::new(SharedString::from(format!("pqa-{act:?}")))
                                .small()
                                .when(active, |b| b.primary())
                                .when(!active, |b| b.ghost())
                                .label(act.label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.cfg_post_queue_action = act;
                                    cx.notify();
                                }))
                        })),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(labeled("完成后 Webhook POST URL（飞书/钉钉/Telegram 等）", Input::new(&app.cfg_webhook_input), cx))
                        .child(labeled("完成后自定义命令（可用 {file} 占位符）", Input::new(&app.cfg_post_cmd_input), cx)),
                ),
        )
        // Site Rules & WebDAV
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("站点专属规则 & WebDAV 远程归档"),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(labeled("域名匹配（如 *.quark.cn / github.com）", Input::new(&app.cfg_rule_domain_input), cx))
                        .child(labeled("专属保存目录（可选）", Input::new(&app.cfg_rule_dir_input), cx))
                        .child(
                            Button::new("cfg-add-rule")
                                .outline()
                                .icon(IconName::Plus)
                                .label("添加直连规则")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.add_site_rule_ui(window, cx);
                                })),
                        ),
                )
                .children(app.snapshot.config.site_rules.clone().into_iter().enumerate().map(|(i, rule)| {
                    let rid = rule.id.clone();
                    theme_glass::glass_row(dark, mat)
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .child(format!(
                                    "{} · {} · 目录: {}",
                                    rule.domain_pattern,
                                    rule.proxy_mode.label(),
                                    rule.save_dir
                                        .map(|p| p.to_string_lossy().into_owned())
                                        .unwrap_or_else(|| "默认".into())
                                )),
                        )
                        .child(
                            Button::new(SharedString::from(format!("del-rule-{i}")))
                                .ghost()
                                .small()
                                .icon(IconName::Trash)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let mut cfg = this.controller.config();
                                    cfg.site_rules.retain(|r| r.id != rid);
                                    let _ = this.controller.save_config(cfg);
                                    this.snapshot = this.controller.snapshot();
                                    this.notify_msg("已删除站点规则", false, cx);
                                })),
                        )
                }))
                .child(
                    Switch::new("cfg-webdav-enable")
                        .label("下载完成后自动上传归档至 WebDAV / NAS")
                        .checked(app.cfg_webdav_enabled)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.cfg_webdav_enabled = *v;
                            cx.notify();
                        })),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(labeled("WebDAV URL", Input::new(&app.cfg_webdav_url_input), cx))
                        .child(labeled("用户名", Input::new(&app.cfg_webdav_user_input), cx))
                        .child(labeled("密码", Input::new(&app.cfg_webdav_pass_input), cx)),
                ),
        )
        // RPC Server
        .child(
            theme_glass::glass_card(dark, mat)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("本地 RPC 接收服务 & 局域网远程投递"),
                )
                .child(
                    h_flex()
                        .gap_4()
                        .flex_wrap()
                        .child(
                            Switch::new("cfg-rpc-enable")
                                .label("启用本地 RPC / MCP 桥接服务")
                                .checked(app.cfg_rpc_enabled)
                                .on_change(cx.listener(|this, val, _, cx| {
                                    this.cfg_rpc_enabled = *val;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Switch::new("cfg-drop-enable")
                                .label("开启手机扫码投递（监听局域网）")
                                .checked(app.cfg_remote_drop)
                                .on_change(cx.listener(|this, val, _, cx| {
                                    this.cfg_remote_drop = *val;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(labeled("监听地址", Input::new(&app.cfg_rpc_host_input), cx))
                        .child(labeled("端口", Input::new(&app.cfg_rpc_port_input), cx))
                        .child(labeled("RPC 密钥（可选）", Input::new(&app.cfg_rpc_secret_input), cx))
                        .child(labeled("远程投递 PIN 码", Input::new(&app.cfg_drop_pin_input), cx)),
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
