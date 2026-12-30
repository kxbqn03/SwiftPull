use crate::app::{Page, SwiftPullApp, TaskFilter};
use crate::theme_glass;
use core_model::{
    DownloadTask, GlassMaterial, SegmentStatus, SourceOrigin, TaskCategory, TaskStatus,
    format_bytes, format_eta, format_speed,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::time::Duration;

pub fn render(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let all_tasks = &app.snapshot.tasks;
    let total_count = all_tasks.len();
    let active_count = app.snapshot.running_count();
    let queued_count = app.snapshot.queued_count();
    let done_count = all_tasks
        .iter()
        .filter(|t| matches!(t.status, TaskStatus::Completed | TaskStatus::DispatchedExternal))
        .count();
    let fail_count = all_tasks
        .iter()
        .filter(|t| t.status == TaskStatus::Failed)
        .count();

    let tasks = app.filtered_tasks(cx);
    let current_filter = app.task_filter;
    let default_threads = app.snapshot.config.default_threads;
    let max_concurrent = app.snapshot.config.max_concurrent_tasks;
    let smart_routing = app.snapshot.config.smart_routing;
    let auto_categorize = app.snapshot.config.auto_categorize;
    let game_mode_active = app.snapshot.game_mode_active;
    let speed_limit = app.snapshot.config.speed_limit_kbps;
    let delete_with_files = app.delete_with_files;
    let selected_task = app
        .selected_task_id
        .as_ref()
        .and_then(|sid| app.snapshot.tasks.iter().find(|t| &t.id == sid).cloned());
    let dark = app.dark_mode;
    let mat = app.glass_material;
    let tokens = theme_glass::tokens(dark, mat);

    let mut task_cards: Vec<AnyElement> = Vec::with_capacity(tasks.len());
    for (idx, t) in tasks.into_iter().enumerate() {
        task_cards.push(render_task_card(idx, t, dark, mat, cx).into_any_element());
    }
    let is_empty = task_cards.is_empty();

    v_flex()
        .size_full()
        .gap_3()
        // Hero Smart Omni-Bar
        .child(
            theme_glass::glass_card(dark, mat)
                .p_3()
                .gap_2p5()
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().child(Input::new(&app.omni_input)))
                        .child(
                            Button::new("btn-omni-go")
                                .primary()
                                .icon(IconName::Sparkles)
                                .label("智能下载")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.submit_omni_input(window, cx);
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .flex_wrap()
                                .child(
                                    Button::new("btn-paste-parse")
                                        .outline()
                                        .small()
                                        .loading(app.paste_resolving)
                                        .icon(IconName::Clipboard)
                                        .label("粘贴批量")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.paste_and_parse(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("btn-import-torrent")
                                        .outline()
                                        .small()
                                        .icon(IconName::Magnet)
                                        .label("导入种子")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.import_torrent_files(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("btn-new-task")
                                        .ghost()
                                        .small()
                                        .icon(IconName::Plus)
                                        .label("高级新建")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.switch_page(Page::NewTask, cx);
                                        })),
                                )
                                .child(
                                    Button::new("btn-start-all")
                                        .ghost()
                                        .small()
                                        .icon(IconName::Play)
                                        .label("全部开始")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.controller.resume_all();
                                            this.snapshot = this.controller.snapshot();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("btn-pause-all")
                                        .ghost()
                                        .small()
                                        .icon(IconName::Pause)
                                        .label("全部暂停")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.controller.pause_all();
                                            this.snapshot = this.controller.snapshot();
                                            cx.notify();
                                        })),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_1p5()
                                .items_center()
                                .child(
                                    Button::new("quick-smart-route")
                                        .small()
                                        .when(smart_routing, |b| b.primary())
                                        .when(!smart_routing, |b| b.ghost())
                                        .icon(IconName::Cpu)
                                        .label("智能路由")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let cfg = this.controller.config();
                                            let next = !cfg.smart_routing;
                                            let _ = this.controller.set_smart_flags(
                                                next,
                                                cfg.auto_categorize,
                                                cfg.auto_failover,
                                            );
                                            this.cfg_smart_routing = next;
                                            this.snapshot = this.controller.snapshot();
                                            this.notify_msg(
                                                if next {
                                                    "已开启智能路由（按协议/站点自动切换最优引擎与线程）"
                                                } else {
                                                    "已关闭智能路由（改为按手动选择引擎）"
                                                },
                                                false,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    Button::new("quick-auto-cat")
                                        .small()
                                        .when(auto_categorize, |b| b.outline())
                                        .when(!auto_categorize, |b| b.ghost())
                                        .icon(IconName::Layers)
                                        .label("自动分类")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let cfg = this.controller.config();
                                            let next = !cfg.auto_categorize;
                                            let _ = this.controller.set_smart_flags(
                                                cfg.smart_routing,
                                                next,
                                                cfg.auto_failover,
                                            );
                                            this.cfg_auto_categorize = next;
                                            this.snapshot = this.controller.snapshot();
                                            this.notify_msg(
                                                if next {
                                                    "已开启自动分类（自动归档至软件/视频/压缩包/BT种子等子目录）"
                                                } else {
                                                    "已关闭自动分类"
                                                },
                                                false,
                                                cx,
                                            );
                                        })),
                                )
                                .child(
                                    Button::new("quick-game-mode")
                                        .small()
                                        .when(game_mode_active || speed_limit > 0, |b| b.primary())
                                        .when(!game_mode_active && speed_limit == 0, |b| b.ghost())
                                        .icon(IconName::Zap)
                                        .label(if game_mode_active {
                                            "游戏限速中".to_string()
                                        } else if speed_limit > 0 {
                                            format!("限速 {}K/s", speed_limit)
                                        } else {
                                            "全速模式".to_string()
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let active = this.snapshot.game_mode_active
                                                || this.snapshot.config.speed_limit_kbps > 0;
                                            if active {
                                                let _ = this.controller.set_speed_limit_quick(0, false);
                                                this.notify_msg("已恢复全速下载（不限速）", false, cx);
                                            } else {
                                                let lim = this.controller.config().game_mode_limit_kbps;
                                                let _ = this.controller.set_speed_limit_quick(lim, true);
                                                this.notify_msg(
                                                    format!("已开启游戏限速模式（上限 {lim} KB/s）"),
                                                    false,
                                                    cx,
                                                );
                                            }
                                            this.snapshot = this.controller.snapshot();
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    Button::new("quick-del-mode")
                                        .small()
                                        .when(delete_with_files, |b| b.outline())
                                        .when(!delete_with_files, |b| b.ghost())
                                        .label(if delete_with_files {
                                            "删除: 连文件删"
                                        } else {
                                            "删除: 仅删记录"
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.delete_with_files = !this.delete_with_files;
                                            let mut cfg = this.controller.config();
                                            cfg.delete_files_on_remove = this.delete_with_files;
                                            let _ = this.controller.save_config(cfg);
                                            this.snapshot = this.controller.snapshot();
                                            this.notify_msg(
                                                if this.delete_with_files {
                                                    "已开启：删除任务时同步删除本地文件（已记住设置）"
                                                } else {
                                                    "已切换：删除任务时仅移除记录（保留本地文件）"
                                                },
                                                false,
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                ),
        )
        // Architectural Control Strip: Filter Tabs | Parallelism & Threads | Search
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_2()
                .child(
                    theme_glass::glass_pill_bar(dark, mat)
                        .child(filter_chip(
                            "flt-all",
                            format!("全部 {total_count}"),
                            TaskFilter::All,
                            current_filter,
                            cx,
                        ))
                        .child(filter_chip(
                            "flt-act",
                            format!("进行中 {active_count}"),
                            TaskFilter::Active,
                            current_filter,
                            cx,
                        ))
                        .child(filter_chip(
                            "flt-q",
                            format!("排队 {queued_count}"),
                            TaskFilter::Queued,
                            current_filter,
                            cx,
                        ))
                        .child(filter_chip(
                            "flt-done",
                            format!("完成 {done_count}"),
                            TaskFilter::Completed,
                            current_filter,
                            cx,
                        ))
                        .child(filter_chip(
                            "flt-fail",
                            format!("失败 {fail_count}"),
                            TaskFilter::Failed,
                            current_filter,
                            cx,
                        )),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .child(
                            theme_glass::glass_pill_bar(dark, mat)
                                .items_center()
                                .px_2()
                                .child(
                                    div()
                                        .pr_1()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("并行:"),
                                )
                                .children([1usize, 3, 5, 8].into_iter().map(|c| {
                                    let is_sel = c == max_concurrent;
                                    Button::new(SharedString::from(format!("conc-{c}")))
                                        .small()
                                        .when(is_sel, |btn| btn.primary())
                                        .when(!is_sel, |btn| btn.ghost())
                                        .label(format!("{c}"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let _ = this.controller.set_max_concurrent(c);
                                            this.cfg_concurrent_input.update(cx, |s, cx| {
                                                s.set_value(c.to_string(), window, cx);
                                            });
                                            this.snapshot = this.controller.snapshot();
                                            this.notify_msg(
                                                format!("队列最大并行下载数已调整为 {c}，排队任务将自动补位"),
                                                false,
                                                cx,
                                            );
                                        }))
                                })),
                        )
                        .child(
                            theme_glass::glass_pill_bar(dark, mat)
                                .items_center()
                                .px_2()
                                .child(
                                    div()
                                        .pr_1()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("线程:"),
                                )
                                .children([16u8, 32, 64, 128].into_iter().map(|t| {
                                    let is_sel = t == default_threads;
                                    Button::new(SharedString::from(format!("def-thr-{t}")))
                                        .small()
                                        .when(is_sel, |btn| btn.primary())
                                        .when(!is_sel, |btn| btn.ghost())
                                        .label(format!("{t}"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            let mut cfg = this.controller.config();
                                            cfg.default_threads = t;
                                            let _ = this.controller.save_config(cfg);
                                            this.selected_threads = t;
                                            this.cfg_threads_input.update(cx, |s, cx| {
                                                s.set_value(t.to_string(), window, cx);
                                            });
                                            this.snapshot = this.controller.snapshot();
                                            this.notify_msg(
                                                format!("默认线程已切换为 {t}，现有未完成任务已热适配"),
                                                false,
                                                cx,
                                            );
                                        }))
                                })),
                        )
                        .child(div().w(px(190.)).child(Input::new(&app.search_input))),
                ),
        )
        // Main area: Task List + optional right-side Task Detail Slide-Over Drawer
        .child(
            h_flex()
                .flex_1()
                .min_h_0()
                .w_full()
                .gap_3()
                .child(
                    v_flex()
                        .id("task-list-scroll")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scroll()
                        .gap_2p5()
                        .when(is_empty, |el| {
                            el.child(
                                theme_glass::glass_card(dark, mat)
                                    .w_full()
                                    .py_12()
                                    .gap_3()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .w(px(48.))
                                            .h(px(48.))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .rounded_2xl()
                                            .border_1()
                                            .border_color(tokens.border_active)
                                            .bg(tokens.accent_start.opacity(0.12))
                                            .text_color(tokens.accent_start)
                                            .child(IconName::Sparkles),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("智能调度引擎已就绪（支持直接拖放 .torrent / .txt 文件）"),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child("在上方粘贴任意链接（支持多行批量）、magnet: 磁力、.torrent、.m3u8、HuggingFace 或网盘分享文字，自动选最优引擎并排队下载"),
                                    )
                                    .child(
                                        h_flex()
                                            .pt_1()
                                            .gap_2()
                                            .flex_wrap()
                                            .justify_center()
                                            .child(Tag::info().outline().child("HTTP / HLS m3u8 · 128T"))
                                            .child(Tag::info().outline().child("BT / 磁力 · 100+ Tracker"))
                                            .child(Tag::info().outline().child("GitHub & HuggingFace 加速"))
                                            .child(Tag::info().outline().child("五大网盘 · 换链无损续传"))
                                            .child(Tag::info().outline().child("Steam 双轨实时遥测")),
                                    ),
                            )
                        })
                        .children(task_cards),
                )
                .when_some(selected_task, |el, sel| {
                    el.child(render_detail_drawer(app, sel, dark, mat, cx))
                }),
        )
}

fn filter_chip(
    id: &'static str,
    label: String,
    target: TaskFilter,
    current: TaskFilter,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let active = target == current;
    Button::new(id)
        .small()
        .when(active, |b| b.primary())
        .when(!active, |b| b.ghost())
        .label(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.task_filter = target;
            cx.notify();
        }))
}

fn render_task_card(
    idx: usize,
    task: DownloadTask,
    dark: bool,
    mat: GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> AnyElement {
    let pct = (task.progress_ratio() * 100.0).clamp(0.0, 100.0);
    let task_id_toggle = task.id.clone();
    let task_id_pri = task.id.clone();
    let task_id_now = task.id.clone();
    let task_id_del = task.id.clone();
    let task_id_detail = task.id.clone();
    let is_dead_magnet = task.is_dead_magnet;
    let save_dir = task.save_dir.clone();
    let folder_hint = save_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let status = task.status;
    let tokens = theme_glass::tokens(dark, mat);

    let status_tag = match status {
        TaskStatus::Completed => Tag::success().child(status.label()),
        TaskStatus::Failed => Tag::danger().child(status.label()),
        TaskStatus::Queued => Tag::warning().child(status.label()),
        TaskStatus::Downloading | TaskStatus::Probing | TaskStatus::Verifying => {
            Tag::primary().child(status.label())
        }
        TaskStatus::DispatchedExternal => Tag::info().child(status.label()),
        _ => Tag::secondary().child(status.label()),
    };

    let size_text = match task.total_bytes {
        Some(total) => format!(
            "{} / {}",
            format_bytes(task.downloaded_bytes),
            format_bytes(total)
        ),
        None => format_bytes(task.downloaded_bytes),
    };

    let is_indeterminate = matches!(status, TaskStatus::Probing)
        || (status == TaskStatus::Downloading && task.total_bytes.is_none());
    let is_running = matches!(
        status,
        TaskStatus::Probing | TaskStatus::Downloading | TaskStatus::Verifying
    );
    let show_steam_telemetry = is_running
        || (status == TaskStatus::Paused
            && (task.downloaded_bytes > 0
                || !task.net_history.is_empty()
                || task.peak_speed_bps > 0));
    let enter_ms = 180u64 + (idx.min(6) as u64) * 32;
    let net_accent = tokens.accent_start;
    let disk_accent = Hsla::from(rgb(if dark { 0x34d399 } else { 0x059669 }));
    let prog_accent = Hsla::from(rgb(if dark { 0xa5b4fc } else { 0x4f46e5 }));
    let peak_text = if task.peak_speed_bps > 0 {
        format!("峰值 {}", format_speed(task.peak_speed_bps))
    } else {
        "网络速率".to_string()
    };
    let disk_main = if status == TaskStatus::Verifying {
        "校验落盘".to_string()
    } else {
        format_speed(task.disk_write_bps)
    };
    let prog_main = if is_indeterminate {
        "探测中".to_string()
    } else {
        format!("{pct:.1}%")
    };
    let prog_sub = if status == TaskStatus::Downloading && task.eta_secs.is_some() {
        format!("{size_text} · 剩余 {}", format_eta(task.eta_secs))
    } else {
        size_text.clone()
    };

    h_flex()
        .w_full()
        .gap_3()
        .items_start()
        .child(theme_glass::render_category_badge(task.category, dark))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                // Top row: filename + badges + actions
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .child(
                            v_flex()
                                .min_w_0()
                                .flex_1()
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .min_w_0()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .truncate()
                                                .child(task.filename.clone()),
                                        )
                                        .child(status_tag)
                                        .child(Tag::secondary().outline().child(task.backend.short_label()))
                                        .when(is_dead_magnet, |el| el.child(Tag::warning().child("疑似断种"))),
                                )
                                .when_some(task.route_reason.clone(), |el, reason| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .truncate()
                                            .child(reason),
                                    )
                                }),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .flex_shrink_0()
                                .when(status == TaskStatus::Queued, |el| {
                                    el.child(
                                        Button::new(SharedString::from(format!("act-pri-{}", task.id)))
                                            .ghost()
                                            .small()
                                            .icon(IconName::ArrowUpToLine)
                                            .label("置顶")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let _ = this.controller.prioritize_task(&task_id_pri);
                                                this.snapshot = this.controller.snapshot();
                                                this.notify_msg("已置顶排队优先级", false, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!("act-now-{}", task.id)))
                                            .outline()
                                            .small()
                                            .icon(IconName::Play)
                                            .label("立即")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let _ = this.controller.force_start_task(&task_id_now);
                                                this.snapshot = this.controller.snapshot();
                                                this.notify_msg("已插队立即开始下载", false, cx);
                                            })),
                                    )
                                })
                                .when(status != TaskStatus::Completed && status != TaskStatus::Queued, |el| {
                                    el.child(
                                        Button::new(SharedString::from(format!("act-tog-{}", task.id)))
                                            .ghost()
                                            .small()
                                            .icon(if is_running {
                                                IconName::Pause
                                            } else {
                                                IconName::Play
                                            })
                                            .label(if is_running {
                                                "暂停"
                                            } else if status == TaskStatus::Failed {
                                                "重试"
                                            } else {
                                                "继续"
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.pause_or_resume(task_id_toggle.clone(), status, cx);
                                            })),
                                    )
                                })
                                .child(
                                    Button::new(SharedString::from(format!("act-det-{}", task.id)))
                                        .ghost()
                                        .small()
                                        .icon(IconName::FileText)
                                        .label("详情")
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.open_task_detail(task_id_detail.clone(), window, cx);
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("act-dir-{}", task.id)))
                                        .ghost()
                                        .small()
                                        .icon(IconName::FolderOpen)
                                        .on_click(cx.listener(move |this, _, _, _| {
                                            this.open_folder(&save_dir);
                                        })),
                                )
                                .child(
                                    Button::new(SharedString::from(format!("act-del-{}", task.id)))
                                        .ghost()
                                        .small()
                                        .icon(IconName::Trash)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.remove_task(task_id_del.clone(), cx);
                                        })),
                                ),
                        ),
                )
                // Steam-style per-task telemetry strip: Network | Disk Write | Progress + Dual Graph
                .when(show_steam_telemetry, |el| {
                    el.child(
                        h_flex()
                            .w_full()
                            .px_3()
                            .py_2()
                            .rounded_xl()
                            .border_1()
                            .border_color(tokens.border)
                            .bg(tokens.well_bg)
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .flex_wrap()
                            .child(
                                h_flex()
                                    .gap_5()
                                    .items_center()
                                    .flex_wrap()
                                    // 1. Network Speed
                                    .child(
                                        v_flex()
                                            .gap_0p5()
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(div().text_xs().text_color(net_accent).child(IconName::Download))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(net_accent)
                                                            .child(format_speed(task.speed_bps)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(peak_text.clone()),
                                            ),
                                    )
                                    // 2. Disk Write Speed
                                    .child(
                                        v_flex()
                                            .gap_0p5()
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(div().text_xs().text_color(disk_accent).child(IconName::HardDrive))
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(disk_accent)
                                                            .child(disk_main.clone()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("磁盘写入"),
                                            ),
                                    )
                                    // 3. Progress & ETA
                                    .child(
                                        v_flex()
                                            .gap_0p5()
                                            .child(
                                                h_flex()
                                                    .gap_1p5()
                                                    .items_center()
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .text_color(prog_accent)
                                                            .child(prog_main.clone()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(prog_sub.clone()),
                                            ),
                                    ),
                            )
                            // Right: Steam-style dual-channel live graph (Network bars + Disk ticks)
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .flex_shrink_0()
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(
                                                h_flex()
                                                    .gap_1()
                                                    .items_center()
                                                    .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(net_accent))
                                                    .child("网"),
                                            )
                                            .child(
                                                h_flex()
                                                    .gap_1()
                                                    .items_center()
                                                    .child(div().w(px(6.)).h(px(6.)).rounded_full().bg(disk_accent))
                                                    .child("盘"),
                                            ),
                                    )
                                    .child(theme_glass::render_steam_telemetry_graph(
                                        &task.net_history,
                                        &task.disk_history,
                                        dark,
                                    )),
                            ),
                    )
                })
                // Precision Liquid Progress Bar (scanner for indeterminate/BT metadata!)
                .child(theme_glass::render_liquid_progress(
                    &task.id,
                    pct,
                    status,
                    is_indeterminate,
                    dark,
                ))
                // Sleek 32-slot segment heatmap for Native tasks
                .when(!task.segments.is_empty(), |el| {
                    let max_show = 32usize;
                    let segs = &task.segments;
                    let total = segs.len();
                    let count = total.min(max_show);
                    let mut visual = Vec::with_capacity(count);
                    for i in 0..count {
                        let start_idx = i * total / count;
                        let end_idx = ((i + 1) * total / count).max(start_idx + 1).min(total);
                        let bucket = &segs[start_idx..end_idx];
                        let color = if bucket.iter().any(|s| s.status == SegmentStatus::Failed) {
                            cx.theme().danger
                        } else if bucket.iter().any(|s| s.status == SegmentStatus::Active) {
                            tokens.accent_start
                        } else if bucket.iter().all(|s| s.status == SegmentStatus::Done) {
                            Hsla::from(rgb(0x10b981))
                        } else {
                            Hsla::from(rgba(if dark { 0xffffff14 } else { 0x0f172a14 }))
                        };
                        visual.push(div().flex_1().h(px(3.)).rounded_full().bg(color));
                    }
                    el.child(h_flex().w_full().gap_0p5().children(visual))
                })
                // Bottom telemetry row
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(
                            h_flex()
                                .gap_3()
                                .items_center()
                                .when(!show_steam_telemetry, |el| {
                                    el.child(if is_indeterminate {
                                        "探测中".to_string()
                                    } else {
                                        format!("{pct:.1}%")
                                    })
                                    .child(size_text)
                                })
                                .when(task.active_threads > 0, |el| {
                                    let is_bt = task.origin == SourceOrigin::BitTorrent
                                        || task.category == TaskCategory::Torrent;
                                    el.child(if is_bt {
                                        format!("{} 连接", task.active_threads)
                                    } else {
                                        format!("{}/{} 线程", task.active_threads, task.threads)
                                    })
                                })
                                .when(!folder_hint.is_empty(), |el| el.child(folder_hint))
                                .when(!task.mirror_urls.is_empty(), |el| {
                                    el.child(format!("+{} 镜像", task.mirror_urls.len()))
                                }),
                        )
                        .child(
                            h_flex()
                                .gap_3()
                                .items_center()
                                .when(!show_steam_telemetry && status == TaskStatus::Downloading && task.speed_bps > 0, |el| {
                                    el.child(
                                        h_flex()
                                            .gap_1p5()
                                            .items_center()
                                            .child(theme_glass::render_pulse_dot(
                                                SharedString::from(format!("dl-dot-{}", task.id)),
                                                tokens.accent_start,
                                                true,
                                            ))
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(tokens.accent_start)
                                                    .child(format_speed(task.speed_bps)),
                                            ),
                                    )
                                    .child(format!("ETA {}", format_eta(task.eta_secs)))
                                })
                                .when_some(task.error.clone(), |el, msg| {
                                    el.child(
                                        div()
                                            .max_w(px(440.))
                                            .truncate()
                                            .text_color(if status == TaskStatus::Failed {
                                                cx.theme().danger
                                            } else {
                                                cx.theme().muted_foreground
                                            })
                                            .child(msg),
                                    )
                                }),
                        ),
                ),
        )
        .px_4()
        .py_3p5()
        .rounded_2xl()
        .border_1()
        .border_color(if is_running {
            tokens.border_active
        } else {
            tokens.border
        })
        .bg(tokens.card_bg)
        .shadow(tokens.card_shadows)
        .hover(move |s| {
            s.border_color(tokens.border_strong)
                .bg(tokens.card_hover_bg)
        })
        .with_animation(
            SharedString::from(format!("card-in-{}-{idx}", task.id)),
            Animation::new(Duration::from_millis(enter_ms))
                .with_easing(ease_out_quint()),
            |el, t| el.opacity(0.25 + 0.75 * t).mt(px((1.0 - t) * 8.0)),
        )
        .into_any_element()
}

fn render_detail_drawer(
    app: &mut SwiftPullApp,
    task: DownloadTask,
    dark: bool,
    mat: GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let tid = task.id.clone();
    let tid_swap = tid.clone();
    let tid_sha = tid.clone();
    let tid_bt = tid.clone();
    let tid_seq = tid.clone();
    let is_bt = task.origin == SourceOrigin::BitTorrent || task.category == TaskCategory::Torrent;
    let bt_seq = task.bt_sequential;
    let bt_files = app.detail_bt_files.clone();
    let bt_peers = app.detail_bt_peers.clone();
    let sha256 = app.detail_sha256.clone();
    let queues = app.snapshot.config.queues.clone();
    let cur_q = task.queue_id.clone();

    theme_glass::glass_card(dark, mat)
        .id("task-detail-drawer")
        .w(px(340.))
        .h_full()
        .flex_shrink_0()
        .overflow_y_scroll()
        .gap_2p5()
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::BOLD)
                        .child("任务详情与高级控制"),
                )
                .child(
                    Button::new("det-close")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.selected_task_id = None;
                            cx.notify();
                        })),
                ),
        )
        .child(
            v_flex()
                .gap_1()
                .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child(task.filename.clone()))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("保存路径: {}", task.save_dir.to_string_lossy())),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .truncate()
                        .child(format!("原始链接: {}", task.url)),
                ),
        )
        // Queue Switcher
        .child(
            h_flex()
                .gap_1p5()
                .flex_wrap()
                .items_center()
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("所属队列:"),
                )
                .children(queues.into_iter().map(|q| {
                    let active = q.id == cur_q;
                    let qid = q.id.clone();
                    let tid_q = tid.clone();
                    Button::new(SharedString::from(format!("det-q-{qid}")))
                        .xsmall()
                        .when(active, |b| b.primary())
                        .when(!active, |b| b.ghost())
                        .label(q.name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let _ = this.controller.set_task_queue(&tid_q, qid.clone());
                            this.snapshot = this.controller.snapshot();
                            this.notify_msg("已切换任务所属队列", false, cx);
                        }))
                })),
        )
        // Expired Direct-Link Hot-Swap
        .child(
            theme_glass::glass_well(dark, mat)
                .gap_1p5()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("过期直链无损换链续传"),
                )
                .child(Input::new(&app.detail_replace_url_input))
                .child(
                    Button::new("det-swap-url")
                        .primary()
                        .small()
                        .icon(IconName::RefreshCw)
                        .label("替换链接并保留进度续传")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.replace_selected_task_url_ui(tid_swap.clone(), window, cx);
                        })),
                ),
        )
        // SHA-256 Local File Verification
        .child(
            theme_glass::glass_well(dark, mat)
                .gap_1p5()
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("本地文件 SHA-256 校验"),
                        )
                        .child(
                            Button::new("det-calc-sha")
                                .outline()
                                .xsmall()
                                .label("立即计算")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.compute_task_sha256_ui(tid_sha.clone(), window, cx);
                                })),
                        ),
                )
                .when_some(sha256, |el, h| {
                    let h_cp = h.clone();
                    el.child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(div().flex_1().min_w_0().text_xs().truncate().child(h))
                            .child(
                                Button::new("det-copy-sha")
                                    .ghost()
                                    .xsmall()
                                    .icon(IconName::Copy)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.copy_to_clipboard(&h_cp, "SHA-256", cx);
                                    })),
                            ),
                    )
                }),
        )
        // BT Controls: Sequential + File List + Live Peers
        .when(is_bt, |el| {
            el.child(
                theme_glass::glass_well(dark, mat)
                    .gap_1p5()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(format!("BT 文件与节点 ({} 文件 / {} 节点)", bt_files.len(), bt_peers.len())),
                            )
                            .child(
                                Button::new("det-bt-refresh")
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::RefreshCw)
                                    .label("刷新")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.refresh_bt_detail_ui(tid_bt.clone(), window, cx);
                                    })),
                            ),
                    )
                    .child(
                        Button::new("det-bt-seq")
                            .small()
                            .when(bt_seq, |b| b.primary())
                            .when(!bt_seq, |b| b.outline())
                            .label(if bt_seq {
                                "顺序下载 (边下边播): 已开启"
                            } else {
                                "开启顺序下载 (优先首尾片)"
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_bt_sequential_ui(tid_seq.clone(), !bt_seq, window, cx);
                            })),
                    )
                    .children(bt_files.into_iter().take(12).map(|f| {
                        let name = std::path::Path::new(&f.path)
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or(f.path);
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(format!(
                                "#{} {} ({})",
                                f.index,
                                name,
                                format_bytes(f.length)
                            ))
                    }))
                    .children(bt_peers.into_iter().take(8).map(|p| {
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .truncate()
                            .child(format!(
                                "{}:{} · ↓{} ↑{}{}",
                                p.ip,
                                p.port,
                                format_speed(p.download_speed),
                                format_speed(p.upload_speed),
                                if p.seeder { " [做种]" } else { "" }
                            ))
                    })),
            )
        })
}
