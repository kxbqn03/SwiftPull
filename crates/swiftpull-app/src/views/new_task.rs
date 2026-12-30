use crate::app::SwiftPullApp;
use crate::theme_glass;
use core_model::{BackendKind, format_bytes};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub fn render(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let selected_threads = app.selected_threads;
    let selected_backend = app.selected_backend;
    let is_resolving = app.is_resolving;
    let mirror_count = app.mirror_urls.len();
    let resolved_size = app.resolved_size;
    let resolved_range = app.resolved_range;
    let resolved_origin = app.resolved_origin;
    let dark = app.dark_mode;
    let mat = app.glass_material;

    v_flex()
        .id("new-task-scroll")
        .size_full()
        .overflow_y_scroll()
        .gap_4()
        // URL / Command Input Card
        .child(
            theme_glass::glass_card(dark, mat)
                .w_full()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("下载链接 / 磁力 / 种子 / LinkSwift 命令"),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&app.url_input)))
                        .child(
                            Button::new("btn-resolve")
                                .outline()
                                .loading(is_resolving)
                                .icon(IconName::Zap)
                                .label("智能解析")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.trigger_smart_resolve(window, cx);
                                })),
                        )
                        .child(
                            Button::new("btn-new-import-torrent")
                                .outline()
                                .icon(IconName::FolderOpen)
                                .label("导入 .torrent")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.import_torrent_files(cx);
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .flex_wrap()
                        .child(Tag::info().outline().child(resolved_origin.label()))
                        .when_some(resolved_size, |el, sz| {
                            el.child(Tag::secondary().child(format!("大小: {}", format_bytes(sz))))
                        })
                        .when_some(resolved_range, |el, ok| {
                            el.child(if ok {
                                Tag::success().child("支持多线程分片")
                            } else {
                                Tag::warning().child("单流下载")
                            })
                        })
                        .when(mirror_count > 0, |el| {
                            el.child(Tag::primary().child(format!("已附加 {mirror_count} 个加速镜像")))
                        }),
                ),
        )
        // Basic options card
        .child(
            theme_glass::glass_card(dark, mat)
                .w_full()
                .child(
                    h_flex()
                        .w_full()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(label_text("文件名", cx))
                                .child(Input::new(&app.filename_input)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(label_text("保存目录", cx))
                                .child(
                                    h_flex()
                                        .gap_1p5()
                                        .child(div().flex_1().child(Input::new(&app.save_dir_input)))
                                        .child(
                                            Button::new("btn-pick-save-dir")
                                                .outline()
                                                .icon(IconName::FolderOpen)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                                                        this.save_dir_input.update(cx, |s, cx| {
                                                            s.set_value(
                                                                dir.to_string_lossy().into_owned(),
                                                                window,
                                                                cx,
                                                            );
                                                        });
                                                    }
                                                })),
                                        ),
                                ),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_6()
                        .items_center()
                        .child(
                            v_flex()
                                .gap_1p5()
                                .child(label_text("并发线程数", cx))
                                .child(
                                    theme_glass::glass_pill_bar(dark, mat)
                                        .children([4u8, 8, 16, 32, 64, 128].into_iter().map(|t| {
                                            let active = t == selected_threads;
                                            Button::new(SharedString::from(format!("thr-{t}")))
                                                .small()
                                                .when(active, |b| b.primary())
                                                .when(!active, |b| b.ghost())
                                                .label(format!("{t}"))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.selected_threads = t;
                                                    cx.notify();
                                                }))
                                        })),
                                ),
                        )
                        .child(
                            v_flex()
                                .gap_1p5()
                                .child(label_text("执行引擎", cx))
                                .child(
                                    theme_glass::glass_pill_bar(dark, mat)
                                        .children(BackendKind::ALL.into_iter().map(|b| {
                                            let active = b == selected_backend;
                                            Button::new(SharedString::from(format!("eng-{}", b.short_label())))
                                                .small()
                                                .when(active, |btn| btn.primary())
                                                .when(!active, |btn| btn.ghost())
                                                .label(b.label())
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.selected_backend = b;
                                                    this.manual_backend_selected = true;
                                                    cx.notify();
                                                }))
                                        })),
                                ),
                        ),
                ),
        )
        // Custom headers & hash verification
        .child(
            theme_glass::glass_card(dark, mat)
                .w_full()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("请求头与完整性校验（可选）"),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(label_text("Cookie", cx))
                        .child(Input::new(&app.cookie_input)),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(label_text("User-Agent", cx))
                                .child(Input::new(&app.ua_input)),
                        )
                        .child(
                            v_flex()
                                .flex_1()
                                .gap_1()
                                .child(label_text("Referer", cx))
                                .child(Input::new(&app.referer_input)),
                        ),
                )
                .child(
                    v_flex()
                        .gap_1()
                        .child(label_text("SHA-256 / SHA-512 (base64) 校验", cx))
                        .child(Input::new(&app.hash_input)),
                ),
        )
        .child(
            h_flex()
                .w_full()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("btn-submit-task")
                        .primary()
                        .icon(IconName::Download)
                        .label("开始下载")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.submit_new_task(window, cx);
                        })),
                ),
        )
}

fn label_text(text: &'static str, cx: &App) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text)
}
