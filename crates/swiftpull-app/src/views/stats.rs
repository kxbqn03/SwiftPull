use crate::app::SwiftPullApp;
use crate::theme_glass;
use core_model::{format_bytes, format_speed};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub fn render(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let stats = app.snapshot.stats.clone();
    let queues = app.snapshot.config.queues.clone();
    let dark = app.dark_mode;
    let mat = app.glass_material;
    let tokens = theme_glass::tokens(dark, mat);

    let max_b = stats
        .by_backend
        .iter()
        .map(|(_, _, b)| *b)
        .max()
        .unwrap_or(1)
        .max(1);
    let max_c = stats
        .by_category
        .iter()
        .map(|(_, _, b)| *b)
        .max()
        .unwrap_or(1)
        .max(1);

    v_flex()
        .id("stats-scroll")
        .size_full()
        .overflow_y_scroll()
        .gap_4()
        // KPI row
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .child(kpi_card(
                    "累计已下载流量",
                    format_bytes(stats.total_downloaded_bytes),
                    tokens.accent_start,
                    dark,
                    mat,
                    cx,
                ))
                .child(kpi_card(
                    "历史最高峰值速率",
                    format_speed(stats.peak_speed_bps),
                    Hsla::from(rgb(0x34d399)),
                    dark,
                    mat,
                    cx,
                ))
                .child(kpi_card(
                    "已完成任务数",
                    format!("{} 个", stats.completed_count),
                    Hsla::from(rgb(0xa78bfa)),
                    dark,
                    mat,
                    cx,
                ))
                .child(kpi_card(
                    "活跃 / 失败",
                    format!("{} / {}", stats.active_count, stats.failed_count),
                    Hsla::from(rgb(0xfbbf24)),
                    dark,
                    mat,
                    cx,
                )),
        )
        // Engine breakdown
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("分引擎流量与任务分布"),
                )
                .when(stats.by_backend.is_empty(), |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("暂无统计数据"),
                    )
                })
                .children(stats.by_backend.into_iter().map(|(bk, cnt, bytes)| {
                    let ratio = (bytes as f32 / max_b as f32).clamp(0.02, 1.0);
                    v_flex()
                        .w_full()
                        .gap_1()
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .text_xs()
                                .child(format!("{} ({cnt} 个任务)", bk.label()))
                                .child(format_bytes(bytes)),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(6.))
                                .rounded_full()
                                .bg(tokens.well_bg)
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui_kit::relative(ratio))
                                        .rounded_full()
                                        .bg(tokens.accent_start),
                                ),
                        )
                })),
        )
        // Category breakdown
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("文件类型流量占比"),
                )
                .children(stats.by_category.into_iter().map(|(cat, cnt, bytes)| {
                    let ratio = (bytes as f32 / max_c as f32).clamp(0.02, 1.0);
                    v_flex()
                        .w_full()
                        .gap_1()
                        .child(
                            h_flex()
                                .w_full()
                                .justify_between()
                                .text_xs()
                                .child(format!("{} ({cnt} 个)", cat.subfolder_name()))
                                .child(format_bytes(bytes)),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(6.))
                                .rounded_full()
                                .bg(tokens.well_bg)
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui_kit::relative(ratio))
                                        .rounded_full()
                                        .bg(Hsla::from(rgb(0x34d399))),
                                ),
                        )
                })),
        )
        // Custom queues overview
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("自定义下载队列与定时计划"),
                )
                .children(queues.into_iter().map(|q| {
                    let sched = match (q.schedule_start_hour, q.schedule_end_hour) {
                        (Some(s), Some(e)) => format!("定时 {:02}:00–{:02}:00", s, e),
                        _ => "全天运行".to_string(),
                    };
                    theme_glass::glass_row(dark, mat)
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(Tag::primary().child(q.name))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(format!("并发上限 {} · {sched}", q.max_concurrent)),
                                ),
                        )
                        .child(if q.enabled {
                            Tag::success().child("已启用")
                        } else {
                            Tag::secondary().child("已停用")
                        })
                })),
        )
}

fn kpi_card(
    label: &'static str,
    value: String,
    accent: Hsla,
    dark: bool,
    mat: core_model::GlassMaterial,
    cx: &App,
) -> impl IntoElement {
    theme_glass::glass_card(dark, mat)
        .flex_1()
        .gap_1()
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label),
        )
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::BOLD)
                .text_color(accent)
                .child(value),
        )
}
