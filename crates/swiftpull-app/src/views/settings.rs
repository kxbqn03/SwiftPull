use crate::app::SwiftPullApp;
use crate::theme_glass;
use core_model::GlassMaterial;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub fn render(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let dark = app.dark_mode;
    let mat = app.glass_material;

    v_flex()
        .id("settings-scroll")
        .size_full()
        .overflow_y_scroll()
        .gap_4()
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
