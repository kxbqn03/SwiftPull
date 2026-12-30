use crate::app::{SettingsTab, SwiftPullApp};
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
    let tab = app.settings_tab;

    v_flex()
        .size_full()
        .gap_3()
        // Pinned Category Navigation Bar + Always-Visible Save Action
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_3()
                .flex_wrap()
                .child(
                    theme_glass::glass_pill_bar(dark, mat)
                        .child(tab_btn("st-gen", "常规与后台", SettingsTab::General, tab, cx))
                        .child(tab_btn("st-dl", "下载与引擎", SettingsTab::Download, tab, cx))
                        .child(tab_btn("st-net", "网络与规则", SettingsTab::Network, tab, cx))
                        .child(tab_btn("st-auto", "自动化与生态", SettingsTab::Automation, tab, cx))
                        .child(tab_btn("st-about", "更新与关于", SettingsTab::About, tab, cx)),
                )
                .child(
                    Button::new("cfg-save-top")
                        .primary()
                        .small()
                        .icon(IconName::Check)
                        .label("保存全部设置")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.save_general_settings(cx);
                        })),
                ),
        )
        // Scrollable Tab Content Area
        .child(
            v_flex()
                .id("settings-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_3()
                .child(match tab {
                    SettingsTab::General => render_general_tab(app, dark, mat, cx).into_any_element(),
                    SettingsTab::Download => render_download_tab(app, dark, mat, cx).into_any_element(),
                    SettingsTab::Network => render_network_tab(app, dark, mat, cx).into_any_element(),
                    SettingsTab::Automation => render_automation_tab(app, dark, mat, cx).into_any_element(),
                    SettingsTab::About => render_about_tab(app, dark, mat, cx).into_any_element(),
                }),
        )
}

fn tab_btn(
    id: &'static str,
    label: &'static str,
    target: SettingsTab,
    cur: SettingsTab,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let active = target == cur;
    Button::new(id)
        .small()
        .when(active, |b| b.primary())
        .when(!active, |b| b.ghost())
        .label(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.settings_tab = target;
            cx.notify();
        }))
}

fn setting_row(
    title: &'static str,
    desc: &'static str,
    control: impl IntoElement,
    dark: bool,
    mat: GlassMaterial,
    cx: &App,
) -> impl IntoElement {
    theme_glass::glass_row(dark, mat)
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .gap_0p5()
                .child(div().text_xs().font_weight(FontWeight::MEDIUM).child(title))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(desc),
                ),
        )
        .child(div().flex_shrink_0().child(control))
}

fn render_general_tab(
    app: &mut SwiftPullApp,
    dark: bool,
    mat: GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let cur_secs = app.snapshot.config.mini_auto_hide_secs;
    let auto_hide = app.snapshot.config.mini_auto_hide_on_idle;

    v_flex()
        .w_full()
        .gap_3()
        // Card 1: Startup & Background
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("启动、后台常驻与清理"),
                )
                .child(setting_row(
                    "开机自动启动 SwiftPull",
                    "写入 Windows 启动项，开机自动静默驻留系统托盘",
                    Switch::new("cfg-autolaunch-top")
                        .checked(app.cfg_auto_launch)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.cfg_auto_launch = *v;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(setting_row(
                    "启动时默认静默挂后台",
                    "打开软件后自动隐藏至系统托盘，不弹出主窗口",
                    Switch::new("cfg-start-minimized")
                        .checked(app.cfg_start_minimized)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.cfg_start_minimized = *v;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(setting_row(
                    "关闭窗口最小化到托盘",
                    "点击主窗关闭按钮后继续在后台接管下载；托盘右键可彻底退出",
                    Switch::new("cfg-tray-top")
                        .checked(app.cfg_minimize_to_tray)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.cfg_minimize_to_tray = *v;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(setting_row(
                    "删除记录时同步删除本地文件",
                    "移除下载任务时同时清理已下载文件（含 BT 目录与 .swp / .aria2 / .part 临时文件）",
                    Switch::new("cfg-delete-with-files")
                        .checked(app.delete_with_files)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.delete_with_files = *v;
                            let mut cfg = this.controller.config();
                            cfg.delete_files_on_remove = *v;
                            let _ = this.controller.save_config(cfg);
                            this.snapshot = this.controller.snapshot();
                            cx.notify();
                        })),
                    dark,
                    mat,
                    cx,
                )),
        )
        // Card 2: Top-Right Draggable Mini Window
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2()
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("右上角可拖动迷你下载浮窗"),
                        )
                        .child(
                            Button::new("cfg-preview-mini")
                                .outline()
                                .small()
                                .icon(IconName::Maximize)
                                .label("预览小窗")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_mini_widget_ex(cx);
                                })),
                        ),
                )
                .child(setting_row(
                    "浏览器接管下载时弹出右上角小窗",
                    "不弹出大主窗打扰浏览，支持自由拖动、一键定位下载文件与打开文件",
                    Switch::new("cfg-popup-mini")
                        .checked(app.cfg_popup_mini_on_incoming)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.cfg_popup_mini_on_incoming = *v;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(setting_row(
                    "下载完成 / 队列为空后自动关闭小窗",
                    "关闭此项则小窗常驻桌面；也可直接在小窗右上角随时切换「常驻 / 自动关闭」",
                    Switch::new("cfg-mini-autohide")
                        .checked(auto_hide)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.cfg_mini_auto_hide = *v;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .when(auto_hide, |el| {
                    el.child(
                        theme_glass::glass_row(dark, mat)
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("队列清空后自动关闭延迟"),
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
        // Card 3: Appearance & Liquid Glass
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("外观与液态玻璃材质"),
                )
                .child(
                    theme_glass::glass_row(dark, mat)
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap_3()
                        .child(
                            v_flex()
                                .gap_1()
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).child("窗口材质（Windows DWM 实时渲染）"))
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
                                .small()
                                .icon(if dark { IconName::Sun } else { IconName::Moon })
                                .label(if dark { "切换为浅色主题" } else { "切换为深色主题" })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.toggle_theme(window, cx);
                                })),
                        ),
                ),
        )
}

fn render_download_tab(
    app: &mut SwiftPullApp,
    dark: bool,
    mat: GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let cur_threads = app.snapshot.config.default_threads;
    let cur_conc = app.snapshot.config.max_concurrent_tasks;

    v_flex()
        .w_full()
        .gap_3()
        // Card 1: Paths & Concurrency
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("保存目录与并发性能"),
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
                                    this.pick_folder_into_input(target, "选择默认保存目录", window, cx);
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(labeled(
                            "高速 SSD 临时缓存工作区（可选，下载完成后自动移至保存目录）",
                            Input::new(&app.cfg_staging_dir_input),
                            cx,
                        ))
                        .child(
                            Button::new("cfg-pick-staging")
                                .outline()
                                .icon(IconName::FolderOpen)
                                .label("浏览")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let target = this.cfg_staging_dir_input.clone();
                                    this.pick_folder_into_input(target, "选择 SSD 临时缓存目录", window, cx);
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .flex_wrap()
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(px(220.))
                                .gap_1()
                                .child(labeled("单任务默认线程 (1-128)", Input::new(&app.cfg_threads_input), cx))
                                .child(
                                    theme_glass::glass_pill_bar(dark, mat).children(
                                        [16u8, 32, 64, 128].into_iter().map(|t| {
                                            let active = cur_threads == t;
                                            Button::new(SharedString::from(format!("cfg-th-{t}")))
                                                .small()
                                                .when(active, |b| b.primary())
                                                .when(!active, |b| b.ghost())
                                                .label(format!("{t}T"))
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.cfg_threads_input.update(cx, |s, cx| {
                                                        s.set_value(t.to_string(), window, cx);
                                                    });
                                                    this.selected_threads = t;
                                                    this.save_general_settings(cx);
                                                }))
                                        }),
                                    ),
                                ),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w(px(220.))
                                .gap_1()
                                .child(labeled("最大并行任务数", Input::new(&app.cfg_concurrent_input), cx))
                                .child(
                                    theme_glass::glass_pill_bar(dark, mat).children(
                                        [1usize, 2, 3, 5, 8].into_iter().map(|c| {
                                            let active = cur_conc == c;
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
                        )
                        .child(
                            div()
                                .w(px(180.))
                                .child(labeled("全局限速 KB/s (0=不限)", Input::new(&app.cfg_speed_limit_input), cx)),
                        ),
                ),
        )
        // Card 2: Smart Routing & BT Trackers
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2()
                .child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("智能调度策略与 BT Tracker"),
                        )
                        .child(
                            Button::new("cfg-sync-trackers")
                                .outline()
                                .small()
                                .loading(app.tracker_syncing)
                                .icon(IconName::RefreshCw)
                                .label(format!(
                                    "同步 100+ Tracker（已缓存 {}）",
                                    app.snapshot.config.cached_trackers.len()
                                ))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.sync_trackers_ui(window, cx);
                                })),
                        ),
                )
                .child(setting_row(
                    "智能引擎自动路由",
                    "BT/磁力/FTP 自动交由 Aria2；网盘走 64-128T 直连；GitHub 自动双路竞速",
                    Switch::new("cfg-smart-routing")
                        .checked(app.cfg_smart_routing)
                        .on_change(cx.listener(|this, val, _, cx| {
                            this.cfg_smart_routing = *val;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(setting_row(
                    "按文件类型自动分类归档",
                    "自动归类到软件安装 / 视频影音 / 音频音乐 / 压缩归档 / 系统镜像 / BT种子子目录",
                    Switch::new("cfg-auto-categorize")
                        .checked(app.cfg_auto_categorize)
                        .on_change(cx.listener(|this, val, _, cx| {
                            this.cfg_auto_categorize = *val;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(setting_row(
                    "下载失败自动切换备用引擎",
                    "故障自愈：Native Rust 与 Aria2 互为备份自动重试一次",
                    Switch::new("cfg-auto-failover")
                        .checked(app.cfg_auto_failover)
                        .on_change(cx.listener(|this, val, _, cx| {
                            this.cfg_auto_failover = *val;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                )),
        )
}

fn render_network_tab(
    app: &mut SwiftPullApp,
    dark: bool,
    mat: GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let rules = app.snapshot.config.site_rules.clone();

    v_flex()
        .w_full()
        .gap_3()
        // Card 1: Proxy, Mirrors & NIC
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("代理、GitHub 加速镜像与出站网卡"),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(labeled("HTTP / SOCKS5 代理地址（留空自动探测，国内网盘/抖音自动直连）", Input::new(&app.cfg_proxy_input), cx))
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
                .child(labeled("GitHub Release 加速镜像前缀（逗号分隔）", Input::new(&app.cfg_github_mirrors_input), cx))
                .child(labeled("本地出站网卡绑定 IP（多网卡分流可选，留空自动）", Input::new(&app.cfg_bind_iface_input), cx)),
        )
        // Card 2: Per-Site Rules
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("站点专属直连与目录规则"),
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
                                .label("添加规则")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.add_site_rule_ui(window, cx);
                                })),
                        ),
                )
                .when(rules.is_empty(), |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("暂无自定义站点规则。添加后命中该域名的任务将自动强制直连并归档至指定目录。"),
                    )
                })
                .children(rules.into_iter().enumerate().map(|(i, rule)| {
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
                })),
        )
}

fn render_automation_tab(
    app: &mut SwiftPullApp,
    dark: bool,
    mat: GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    v_flex()
        .w_full()
        .gap_3()
        // Card 1: Desktop Automation & Post-Completion
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("桌面自动化与下载完成动作"),
                )
                .child(setting_row(
                    "下载防休眠 (WakeLock)",
                    "存在活跃下载任务时阻止 Windows 自动休眠断网",
                    Switch::new("cfg-wakelock")
                        .checked(app.cfg_prevent_sleep)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.cfg_prevent_sleep = *v;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(setting_row(
                    "剪贴板智能监听",
                    "后台自动检测复制的磁力/直链并快捷提示入队",
                    Switch::new("cfg-clip-mon")
                        .checked(app.cfg_clipboard_monitor)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.cfg_clipboard_monitor = *v;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(setting_row(
                    "全屏游戏自动降速",
                    "检测到全屏 Direct3D 游戏时自动启用限速防止掉帧跳 Ping",
                    Switch::new("cfg-gamemode")
                        .checked(app.cfg_auto_game_mode)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.cfg_auto_game_mode = *v;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(setting_row(
                    "自动解压 .zip 压缩包",
                    "下载完成后自动纯 Rust 解压到同名目录",
                    Switch::new("cfg-unzip")
                        .checked(app.cfg_auto_extract)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.cfg_auto_extract = *v;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(setting_row(
                    "解压完成后删除原压缩包",
                    "仅在开启自动解压后生效，节省磁盘空间",
                    Switch::new("cfg-del-zip")
                        .checked(app.cfg_delete_archive)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.cfg_delete_archive = *v;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(
                    theme_glass::glass_row(dark, mat)
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("全部下载完成后动作"),
                        )
                        .child(
                            theme_glass::glass_pill_bar(dark, mat).children(
                                core_model::PostQueueAction::ALL.into_iter().map(|act| {
                                    let active = app.cfg_post_queue_action == act;
                                    Button::new(SharedString::from(format!("pqa-{act:?}")))
                                        .small()
                                        .when(active, |b| b.primary())
                                        .when(!active, |b| b.ghost())
                                        .label(act.label())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.cfg_post_queue_action = act;
                                            this.save_general_settings(cx);
                                        }))
                                }),
                            ),
                        ),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(labeled("游戏模式限速 (KB/s)", Input::new(&app.cfg_game_limit_input), cx))
                        .child(labeled("完成后 Webhook URL（飞书/钉钉/Telegram）", Input::new(&app.cfg_webhook_input), cx))
                        .child(labeled("完成后自定义命令（可用 {file}）", Input::new(&app.cfg_post_cmd_input), cx)),
                ),
        )
        // Card 2: RPC & Remote Drop
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("本地 RPC 桥接与局域网手机投递"),
                )
                .child(setting_row(
                    "启用本地 RPC / MCP 桥接服务",
                    "供浏览器伴侣扩展、LinkSwift 与 AI Agent（MCP）推送下载任务",
                    Switch::new("cfg-rpc-enable")
                        .checked(app.cfg_rpc_enabled)
                        .on_change(cx.listener(|this, val, _, cx| {
                            this.cfg_rpc_enabled = *val;
                            cx.notify();
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(setting_row(
                    "开启局域网手机扫码投递（Remote Drop）",
                    "允许同 Wi-Fi 手机浏览器通过 PIN 码向本机投递链接",
                    Switch::new("cfg-drop-enable")
                        .checked(app.cfg_remote_drop)
                        .on_change(cx.listener(|this, val, _, cx| {
                            this.cfg_remote_drop = *val;
                            cx.notify();
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(
                    h_flex()
                        .gap_3()
                        .child(labeled("监听地址", Input::new(&app.cfg_rpc_host_input), cx))
                        .child(labeled("端口", Input::new(&app.cfg_rpc_port_input), cx))
                        .child(labeled("RPC 密钥（可选）", Input::new(&app.cfg_rpc_secret_input), cx))
                        .child(labeled("投递 PIN 码", Input::new(&app.cfg_drop_pin_input), cx)),
                ),
        )
        // Card 3: WebDAV
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("WebDAV / NAS 自动云归档"),
                )
                .child(setting_row(
                    "下载完成后自动上传至 WebDAV",
                    "适用于群晖 / Alist / Nextcloud 等私有云归档",
                    Switch::new("cfg-webdav-enable")
                        .checked(app.cfg_webdav_enabled)
                        .on_change(cx.listener(|this, v, _, cx| {
                            this.cfg_webdav_enabled = *v;
                            cx.notify();
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .child(
                    h_flex()
                        .gap_3()
                        .child(labeled("WebDAV URL", Input::new(&app.cfg_webdav_url_input), cx))
                        .child(labeled("用户名", Input::new(&app.cfg_webdav_user_input), cx))
                        .child(labeled("密码", Input::new(&app.cfg_webdav_pass_input), cx)),
                ),
        )
}

fn render_about_tab(
    app: &mut SwiftPullApp,
    dark: bool,
    mat: GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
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
            Tag::success().outline().child(format!("已是最新版 v{current_version}"))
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
    let default_dir = app.snapshot.config.default_save_dir.clone();
    let data_dir = storage::default_app_data_dir();

    v_flex()
        .w_full()
        .gap_3()
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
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
                .child(setting_row(
                    "启动时自动检测 GitHub 新版本",
                    "支持 SHA-256 校验与一键静默覆盖重启",
                    Switch::new("cfg-auto-update")
                        .checked(app.cfg_auto_update)
                        .on_change(cx.listener(|this, val, _, cx| {
                            this.cfg_auto_update = *val;
                            this.save_general_settings(cx);
                        })),
                    dark,
                    mat,
                    cx,
                ))
                .when_some(available_info, |el, info| {
                    let preview: String = info.notes.lines().take(6).collect::<Vec<_>>().join("\n");
                    el.child(
                        theme_glass::glass_well(dark, mat)
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("新版本 v{} · 附件: {}", info.version, info.asset_name)),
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
                    el.child(div().text_xs().text_color(cx.theme().danger).child(msg))
                }),
        )
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("快捷目录与项目信息"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "SwiftPull v{APP_VERSION} · 100% 纯 Rust（GPUI Apple Liquid Glass），无 Electron / WebView 内存开销。"
                        )),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("about-open-dl")
                                .outline()
                                .small()
                                .icon(IconName::FolderOpen)
                                .label("打开默认下载目录")
                                .on_click(cx.listener(move |this, _, _, _| {
                                    this.open_folder(&default_dir);
                                })),
                        )
                        .child(
                            Button::new("about-open-data")
                                .outline()
                                .small()
                                .icon(IconName::FolderOpen)
                                .label("打开配置与内置引擎目录")
                                .on_click(cx.listener(move |this, _, _, _| {
                                    this.open_folder(&data_dir);
                                })),
                        )
                        .child(
                            Button::new("about-open-repo")
                                .ghost()
                                .small()
                                .icon(IconName::Globe)
                                .label("访问 GitHub 仓库")
                                .on_click(cx.listener(|this, _, _, _| {
                                    this.open_external_url("https://github.com/kxbqn03/SwiftPull");
                                })),
                        ),
                ),
        )
}

fn labeled(label: &'static str, input: impl IntoElement, cx: &App) -> impl IntoElement {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(input)
}
