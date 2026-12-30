use crate::app::{Page, SwiftPullApp, TaskFilter};
use crate::theme_glass;
use core_model::{
    BackendKind, DownloadTask, GlassMaterial, SegmentStatus, TaskStatus, format_bytes, format_eta,
    format_speed,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub fn render(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let tasks = app.filtered_tasks(cx);
    let current_filter = app.task_filter;
    let default_backend = app.snapshot.config.default_backend;
    let default_threads = app.snapshot.config.default_threads;
    let dark = app.dark_mode;
    let mat = app.glass_material;

    let mut task_cards: Vec<AnyElement> = Vec::with_capacity(tasks.len());
    for t in tasks {
        task_cards.push(render_task_card(t, dark, mat, cx).into_any_element());
    }
    let is_empty = task_cards.is_empty();

    v_flex()
        .size_full()
        .gap_3()
        // Toolbar
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Button::new("btn-new-task")
                                .primary()
                                .small()
                                .icon(IconName::Plus)
                                .label("新建任务")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.switch_page(Page::NewTask, cx);
                                })),
                        )
                        .child(
                            Button::new("btn-paste-parse")
                                .outline()
                                .small()
                                .loading(app.paste_resolving)
                                .icon(IconName::Clipboard)
                                .label("粘贴解析")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.paste_and_parse(window, cx);
                                })),
                        )
                        .child(
                            Button::new("btn-import-torrent")
                                .outline()
                                .small()
                                .icon(IconName::FolderOpen)
                                .label("导入种子")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.import_torrent_files(cx);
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
                        .gap_2()
                        .items_center()
                        .child(div().w(px(230.)).child(Input::new(&app.search_input))),
                ),
        )
        // Frosted Pill Bars: Filter Tabs + Default Thread & Engine Selector
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_2()
                .child(
                    theme_glass::glass_pill_bar(dark, mat)
                        .child(filter_chip("flt-all", "全部", TaskFilter::All, current_filter, cx))
                        .child(filter_chip("flt-act", "下载中", TaskFilter::Active, current_filter, cx))
                        .child(filter_chip("flt-done", "已完成", TaskFilter::Completed, current_filter, cx))
                        .child(filter_chip("flt-fail", "失败", TaskFilter::Failed, current_filter, cx)),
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
                                        .child("默认线程:"),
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
                                                format!("默认线程已切换为 {t}，现有任务已自动应用新配置"),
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
                                        .child("RPC 引擎:"),
                                )
                                .children(BackendKind::ALL.into_iter().map(|b| {
                                    let is_sel = b == default_backend;
                                    Button::new(SharedString::from(format!("def-be-{}", b.short_label())))
                                        .small()
                                        .when(is_sel, |btn| btn.primary())
                                        .when(!is_sel, |btn| btn.ghost())
                                        .label(b.short_label())
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let mut cfg = this.controller.config();
                                            cfg.default_backend = b;
                                            let _ = this.controller.save_config(cfg);
                                            this.snapshot = this.controller.snapshot();
                                            this.notify_msg(
                                                format!("LinkSwift 推送默认将由 {} 处理", b.label()),
                                                false,
                                                cx,
                                            );
                                        }))
                                })),
                        ),
                ),
        )
        // Task List
        .child(
            v_flex()
                .id("task-list-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_3()
                .when(is_empty, |el| {
                    el.child(
                        theme_glass::glass_card(dark, mat)
                            .w_full()
                            .py_16()
                            .gap_2p5()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(IconName::Download),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("暂无下载任务"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("点击「新建任务」输入直链，或在浏览器通过 LinkSwift 一键推送至此"),
                            ),
                    )
                })
                .children(task_cards),
        )
}

fn filter_chip(
    id: &'static str,
    label: &'static str,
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
    task: DownloadTask,
    dark: bool,
    mat: GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> AnyElement {
    let pct = (task.progress_ratio() * 100.0).clamp(0.0, 100.0);
    let task_id_toggle = task.id.clone();
    let task_id_del = task.id.clone();
    let save_dir = task.save_dir.clone();
    let status = task.status;
    let tokens = theme_glass::tokens(dark, mat);

    let status_tag = match status {
        TaskStatus::Completed => Tag::success().child(status.label()),
        TaskStatus::Failed => Tag::danger().child(status.label()),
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

    theme_glass::glass_task_card(dark, mat, status.is_active())
        // Top row: filename + tags + actions
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .min_w_0()
                        .flex_1()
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
                        .child(Tag::info().outline().child(task.origin.label())),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .flex_shrink_0()
                        .when(status != TaskStatus::Completed, |el| {
                            el.child(
                                Button::new(SharedString::from(format!("act-tog-{}", task.id)))
                                    .ghost()
                                    .small()
                                    .icon(if status.is_active() {
                                        IconName::Pause
                                    } else {
                                        IconName::Play
                                    })
                                    .label(if status.is_active() {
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
        // Liquid Glass Shimmer Progress Bar
        .child(theme_glass::render_liquid_progress(
            &task.id, pct, status, dark,
        ))
        // Mini segment chunk visualization strip (bucketed across all segments)
        .when(!task.segments.is_empty(), |el| {
            let max_show = 48usize;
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
                    Hsla::from(rgba(if dark { 0xffffff1c } else { 0x0f172a18 }))
                };
                visual.push(div().flex_1().h(px(5.)).rounded_full().bg(color));
            }
            el.child(h_flex().w_full().gap_0p5().children(visual))
        })
        // Bottom stats row
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(format!("{pct:.1}%"))
                        .child(size_text)
                        .when(task.active_threads > 0, |el| {
                            el.child(format!("{}/{} 线程", task.active_threads, task.threads))
                        })
                        .when(!task.mirror_urls.is_empty(), |el| {
                            el.child(format!("+{} 镜像源", task.mirror_urls.len()))
                        }),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .items_center()
                        .when(status == TaskStatus::Downloading, |el| {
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
                            .child(format!("剩余 {}", format_eta(task.eta_secs)))
                        })
                        .when_some(task.error.clone(), |el, msg| {
                            el.child(
                                div()
                                    .max_w(px(360.))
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
        )
        .into_any_element()
}
