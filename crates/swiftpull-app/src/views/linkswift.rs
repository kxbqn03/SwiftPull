use crate::app::SwiftPullApp;
use crate::theme_glass;
use core_model::GlassMaterial;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub fn render(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let cfg = app.snapshot.config.clone();
    let rpc_online = app.snapshot.rpc_online;
    let rpc_addr = app.snapshot.rpc_addr.clone();
    let rpc_error = app.snapshot.rpc_error.clone();
    let logs = app.snapshot.push_logs.clone();
    let dark = app.dark_mode;
    let mat = app.glass_material;

    let aria2_url = format!("http://{rpc_addr}/jsonrpc");
    let gopeed_url = format!("http://{rpc_addr}");
    let idm_url = format!("http://{rpc_addr}/client/swiftpull");

    v_flex()
        .id("linkswift-scroll")
        .size_full()
        .overflow_y_scroll()
        .gap_4()
        // Status & Endpoints
        .child(
            theme_glass::glass_card(dark, mat)
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(theme_glass::render_pulse_dot(
                                    "ls-rpc-dot",
                                    if rpc_online {
                                        Hsla::from(rgb(0x22c55e))
                                    } else {
                                        cx.theme().danger
                                    },
                                    rpc_online,
                                ))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("LinkSwift 本地接收服务"),
                                )
                                .child(if rpc_online {
                                    Tag::success().child("运行中")
                                } else {
                                    Tag::danger().child("未运行")
                                }),
                        )
                        .child(
                            Button::new("ls-restart")
                                .outline()
                                .small()
                                .icon(IconName::RefreshCw)
                                .label("重启服务")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.controller.restart_rpc_server();
                                    this.notify_msg("已重启 LinkSwift RPC 服务", false, cx);
                                })),
                        ),
                )
                .when_some(rpc_error, |el, err| {
                    el.child(div().text_xs().text_color(cx.theme().danger).child(err))
                })
                .child(endpoint_row(
                    "cp-aria2",
                    "Aria2 RPC 协议（推荐）",
                    aria2_url,
                    format!(
                        "在 LinkSwift 设置 → Aria2 服务器填入 域名 http://{}  端口 {}  路径 /jsonrpc",
                        cfg.rpc_host, cfg.rpc_port
                    ),
                    dark,
                    mat,
                    cx,
                ))
                .child(endpoint_row(
                    "cp-gopeed",
                    "Gopeed REST 协议",
                    gopeed_url,
                    "POST /api/v1/tasks — 原生携带 Cookie / User-Agent / Referer 请求头".to_string(),
                    dark,
                    mat,
                    cx,
                ))
                .child(endpoint_row(
                    "cp-idm",
                    "LinkSwift IDM 桥接协议",
                    idm_url,
                    "POST /client/{id} — 直接解析 LinkSwift 的 MSG# 长度前缀请求头协议".to_string(),
                    dark,
                    mat,
                    cx,
                )),
        )
        // Incoming Push Logs
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("最近推送记录（{} 条）", logs.len())),
                )
                .when(logs.is_empty(), |el| {
                    el.child(
                        div()
                            .py_6()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("尚未收到 LinkSwift 推送。在浏览器安装 hmjz100/LinkSwift 脚本并填入上方地址即可一键推送百度/夸克/阿里/迅雷/123 等八大网盘直链。"),
                    )
                })
                .children(logs.into_iter().take(20).map(|log| {
                    theme_glass::glass_row(dark, mat)
                        .px_3()
                        .py_2()
                        .gap_2()
                        .items_center()
                        .justify_between()
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .min_w_0()
                                .flex_1()
                                .child(Tag::info().outline().child(log.protocol))
                                .child(div().text_xs().truncate().child(log.filename)),
                        )
                        .child(Tag::success().child(log.status))
                })),
        )
}

fn endpoint_row(
    id: &'static str,
    title: &'static str,
    value: String,
    hint: String,
    dark: bool,
    mat: GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let val_copy = value.clone();
    theme_glass::glass_well(dark, mat)
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .min_w_0()
                        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().primary)
                                .truncate()
                                .child(value),
                        ),
                )
                .child(
                    Button::new(id)
                        .ghost()
                        .small()
                        .icon(IconName::Copy)
                        .label("复制")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.copy_to_clipboard(&val_copy, title, cx);
                        })),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(hint),
        )
}
