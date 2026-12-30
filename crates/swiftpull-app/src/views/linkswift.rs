use crate::app::{SwiftPullApp, TargetBrowser};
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
    let mcp_url = format!("http://{rpc_addr}/mcp");
    let mcp_json = format!(
        "{{\"mcpServers\":{{\"swiftpull\":{{\"url\":\"{mcp_url}\"}}}}}}"
    );
    let drop_url = app
        .snapshot
        .remote_drop_url
        .clone()
        .unwrap_or_else(|| format!("http://{rpc_addr}/drop"));
    let drop_pin = cfg.remote_drop_pin.clone();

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
                ))
                .child(endpoint_row(
                    "cp-mcp",
                    "MCP Server（AI Agent 公用下载接口 · Streamable HTTP 2025-03-26）",
                    mcp_url.clone(),
                    "POST /mcp — 全局兼容 Antigravity / Claude Code / Codex / Cursor，提供 9 个下载与等待工具（直链/GitHub/HF/BT/视频/网盘）".to_string(),
                    dark,
                    mat,
                    cx,
                )),
        )
        // Browser Companion Extension (One-Click Install) + MCP JSON
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    h_flex()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Chrome / Edge 浏览器伴侣扩展（一键安装） & MCP 配置"),
                        )
                        .child(Tag::success().outline().child("Manifest V3 零依赖")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("自动接管浏览器大文件下载并透传 Cookie / Referer / UA 至本地 SwiftPull。点击下方一键安装会自动拉起浏览器扩展页、定位扩展文件夹并复制路径：开启右上角「开发人员模式」后将文件夹直接拖入扩展页或点「加载解压缩的扩展」→ Ctrl+V 即可。"),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("install-ext-edge")
                                .primary()
                                .small()
                                .icon(IconName::Globe)
                                .label("一键安装到 Edge")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.install_browser_extension_ui(TargetBrowser::Edge, cx);
                                })),
                        )
                        .child(
                            Button::new("install-ext-chrome")
                                .primary()
                                .small()
                                .icon(IconName::Globe)
                                .label("一键安装到 Chrome")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.install_browser_extension_ui(TargetBrowser::Chrome, cx);
                                })),
                        )
                        .child(
                            Button::new("open-browser-ext")
                                .outline()
                                .small()
                                .icon(IconName::FolderOpen)
                                .label("打开扩展目录")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.open_browser_extension_dir(cx);
                                })),
                        )
                        .child(
                            Button::new("cp-ext-path")
                                .ghost()
                                .small()
                                .icon(IconName::Copy)
                                .label("复制扩展路径")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.copy_browser_extension_dir(cx);
                                })),
                        )
                        .child(
                            Button::new("cp-mcp-json")
                                .outline()
                                .small()
                                .icon(IconName::Copy)
                                .label("复制 MCP 配置 JSON")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.copy_to_clipboard(&mcp_json, "MCP JSON 配置", cx);
                                })),
                        ),
                ),
        )
        // Mobile Remote Drop QR (Full-Width Card — Zero Clipping)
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
                                .child("手机扫码远程投递（Remote Drop）"),
                        )
                        .child(Tag::info().child(format!("PIN: {drop_pin}"))),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_4()
                        .items_center()
                        .child(div().flex_shrink_0().child(render_mini_qr(&drop_url)))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child("同一局域网手机扫码打开投递页，粘贴磁力 / 直链 / 抖音 / 网盘分享链接即可直发本机电脑下载（需在系统设置开启局域网投递或监听 0.0.0.0）。"),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(cx.theme().primary)
                                        .truncate()
                                        .child(drop_url.clone()),
                                )
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .flex_wrap()
                                        .child({
                                            let u = drop_url.clone();
                                            Button::new("cp-drop-url")
                                                .outline()
                                                .small()
                                                .icon(IconName::Copy)
                                                .label("复制投递地址")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.copy_to_clipboard(&u, "远程投递地址", cx);
                                                }))
                                        })
                                        .child({
                                            let u = drop_url.clone();
                                            Button::new("open-drop-url")
                                                .ghost()
                                                .small()
                                                .icon(IconName::Globe)
                                                .label("本机预览投递页")
                                                .on_click(cx.listener(move |this, _, _, _cx| {
                                                    this.open_external_url(&u);
                                                }))
                                        }),
                                ),
                        ),
                ),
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

fn render_mini_qr(content: &str) -> AnyElement {
    let Ok(code) = qrcode::QrCode::new(content.as_bytes()) else {
        return div().into_any_element();
    };
    let width = code.width();
    let colors = code.to_colors();
    let cell = 2.5f32;
    let mut rows = Vec::with_capacity(width);
    for y in 0..width {
        let mut cells = Vec::with_capacity(width);
        for x in 0..width {
            let is_dark = matches!(colors[y * width + x], qrcode::Color::Dark);
            cells.push(
                div()
                    .w(px(cell))
                    .h(px(cell))
                    .bg(if is_dark { rgb(0x0f172a) } else { rgb(0xffffff) }),
            );
        }
        rows.push(h_flex().children(cells));
    }
    v_flex()
        .p_1p5()
        .rounded_lg()
        .bg(rgb(0xffffff))
        .flex_shrink_0()
        .children(rows)
        .into_any_element()
}
