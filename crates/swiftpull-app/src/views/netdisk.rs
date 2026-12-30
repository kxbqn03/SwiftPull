use crate::app::{NetdiskTab, SwiftPullApp};
use crate::theme_glass;
use core_model::{
    BackendKind, GlassMaterial, NetdiskEntry, ShareFileItem, ShareProvider, format_bytes,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use parser::qr_login::QrProvider;
use std::sync::Arc;

pub fn render(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let tab = app.netdisk_tab;
    let netdisk_backend = app.netdisk_backend;
    let quark_ok = app.quark_logged_in;
    let baidu_ok = app.baidu_logged_in;
    let dark = app.dark_mode;
    let mat = app.glass_material;
    let qr_card = render_qr_card(app, cx);

    v_flex()
        .size_full()
        .gap_3()
        // Tab selector + target backend
        .child(
            h_flex()
                .w_full()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_2()
                .child(
                    theme_glass::glass_pill_bar(dark, mat)
                        .child(tab_btn("nd-share", "分享链接（免登录）", NetdiskTab::ShareLink, tab, cx))
                        .child(tab_btn("nd-quark", "夸克网盘", NetdiskTab::Quark, tab, cx))
                        .child(tab_btn("nd-baidu", "百度网盘", NetdiskTab::Baidu, tab, cx))
                        .child(tab_btn("nd-gh", "GitHub 加速", NetdiskTab::GitHub, tab, cx)),
                )
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .child(
                            Button::new("nd-qr-quark")
                                .small()
                                .when(quark_ok, |b| b.outline())
                                .when(!quark_ok, |b| b.primary())
                                .label(if quark_ok { "夸克已登录（重扫）" } else { "夸克扫码登录" })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.start_qr_login(QrProvider::Quark, window, cx);
                                })),
                        )
                        .child(
                            Button::new("nd-qr-baidu")
                                .small()
                                .outline()
                                .label(if baidu_ok { "百度已登录（重扫）" } else { "百度扫码登录" })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.start_qr_login(QrProvider::Baidu, window, cx);
                                })),
                        )
                        .child(
                            div()
                                .pl_2()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("下载至:"),
                        )
                        .children(BackendKind::ALL.into_iter().map(|b| {
                            let active = b == netdisk_backend;
                            Button::new(SharedString::from(format!("nd-be-{}", b.short_label())))
                                .small()
                                .when(active, |btn| btn.primary())
                                .when(!active, |btn| btn.ghost())
                                .label(b.short_label())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.netdisk_backend = b;
                                    cx.notify();
                                }))
                        })),
                ),
        )
        .when_some(qr_card, |el, card| el.child(card))
        .child(match tab {
            NetdiskTab::ShareLink => render_share_link(app, cx).into_any_element(),
            NetdiskTab::Quark => render_quark(app, cx).into_any_element(),
            NetdiskTab::Baidu => render_baidu(app, cx).into_any_element(),
            NetdiskTab::GitHub => render_github(app, cx).into_any_element(),
        })
}

fn render_qr_card(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> Option<AnyElement> {
    if !app.qr_loading && app.qr_session.is_none() {
        return None;
    }
    let status_text = app.qr_status_text.clone();
    let sess_opt = app.qr_session.clone();
    let provider_for_refresh = sess_opt.as_ref().map(|s| s.provider).unwrap_or(QrProvider::Quark);
    let title = format!("{} — 官方扫码登录", provider_for_refresh.label());

    let qr_visual: AnyElement = if let Some(sess) = &sess_opt {
        if let Some(matrix) = &sess.qr_matrix {
            let mut rows = Vec::with_capacity(matrix.len());
            for row in matrix {
                let mut cells = Vec::with_capacity(row.len());
                for &dark in row {
                    cells.push(
                        div()
                            .w(px(4.))
                            .h(px(4.))
                            .bg(if dark { rgb(0x111827) } else { rgb(0xffffff) }),
                    );
                }
                rows.push(h_flex().gap_0().children(cells));
            }
            div()
                .p_2()
                .rounded_md()
                .bg(rgb(0xffffff))
                .child(v_flex().gap_0().children(rows))
                .into_any_element()
        } else if let Some(png_bytes) = &sess.qr_png {
            let image = Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes.clone()));
            div()
                .p_2()
                .rounded_md()
                .bg(rgb(0xffffff))
                .child(img(image).w(px(156.)).h(px(156.)))
                .into_any_element()
        } else {
            div().text_xs().child("二维码加载中...").into_any_element()
        }
    } else {
        div()
            .w(px(156.))
            .h(px(156.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().border)
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child("正在生成二维码...")
            .into_any_element()
    };

    let tokens = theme_glass::tokens(app.dark_mode, app.glass_material);
    let qr_gen = app.qr_generation;
    Some(
        h_flex()
            .w_full()
            .p_4()
            .gap_4()
            .rounded_2xl()
            .border_1()
            .border_color(tokens.border_active)
            .bg(tokens.card_bg)
            .shadow(tokens.floating_shadows)
            .items_center()
            .with_spring(
                SharedString::from(format!("qr-card-spring-{qr_gen}")),
                SpringAnimation::new(SpringConfig::new(260.0, 22.0, 1.0))
                    .to(px(0.0))
                    .from(px(-14.0)),
                |el, dy| el.mt(dy),
            )
            .child(qr_visual)
            .child(
                v_flex()
                    .flex_1()
                    .gap_2()
                    .child(div().text_sm().font_weight(FontWeight::BOLD).child(title))
                    .child(div().text_xs().text_color(cx.theme().foreground).child(status_text))
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("扫码确认后，登录凭据将自动加密保存到 Windows 凭据库，无需打开浏览器、无需手动复制 Cookie。"),
                    )
                    .child(
                        h_flex()
                            .pt_1()
                            .gap_2()
                            .child(
                                Button::new("qr-refresh-btn")
                                    .outline()
                                    .small()
                                    .icon(IconName::RefreshCw)
                                    .label("刷新二维码")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.start_qr_login(provider_for_refresh, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("qr-close-btn")
                                    .ghost()
                                    .small()
                                    .icon(IconName::X)
                                    .label("关闭")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.close_qr_login(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element(),
    )
}

fn render_share_link(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let loading = app.share_loading;
    let parsed_opt = app.share_result.clone();
    let dark = app.dark_mode;
    let mat = app.glass_material;
    let mut item_rows: Vec<AnyElement> = Vec::new();
    let mut header_info: Option<(ShareProvider, Option<String>, Option<String>)> = None;

    if let Some(parsed) = parsed_opt {
        header_info = Some((
            parsed.provider,
            parsed.title.clone(),
            parsed.note.clone(),
        ));
        for item in parsed.items {
            item_rows.push(render_share_row(item, dark, mat, cx).into_any_element());
        }
    }
    let has_rows = !item_rows.is_empty();
    let inline_cookie_provider = header_info
        .as_ref()
        .map(|(p, _, _)| *p)
        .filter(|p| matches!(p, ShareProvider::Quark | ShareProvider::Baidu));

    v_flex()
        .flex_1()
        .min_h_0()
        .gap_3()
        .child(
            theme_glass::glass_card(dark, mat)
                .p_3p5()
                .gap_2p5()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().child(Input::new(&app.share_text_input)))
                        .child(div().w(px(130.)).child(Input::new(&app.share_pwd_input)))
                        .child(
                            Button::new("share-parse-btn")
                                .primary()
                                .loading(loading)
                                .icon(IconName::Zap)
                                .label("免登录解析")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.parse_share_link_ui(window, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("支持直接粘贴含提取码的整段分享文字：123云盘 / 蓝奏云支持免登录直出下载地址；夸克 / 天翼 / 百度支持免登录读取文件列表（受平台官方策略影响，大文件直链可能需要本人 Cookie 或浏览器 LinkSwift 推送）。"),
                )
                .when_some(header_info, |el, (provider, title, note)| {
                    el.child(
                        v_flex()
                            .pt_1()
                            .gap_1()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(Tag::primary().child(provider.label()))
                                    .when_some(title, |el2, t| {
                                        el2.child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child(t))
                                    }),
                            )
                            .when_some(note, |el2, n| {
                                el2.child(div().text_xs().text_color(cx.theme().muted_foreground).child(n))
                            }),
                    )
                })
                .when_some(inline_cookie_provider, |el, provider| {
                    let is_quark = provider == ShareProvider::Quark;
                    let ck_input = if is_quark {
                        &app.quark_cookie_input
                    } else {
                        &app.baidu_cookie_input
                    };
                    let btn_id = if is_quark { "sh-save-qk-ck" } else { "sh-save-bd-ck" };
                    el.child(
                        h_flex()
                            .pt_1()
                            .gap_2()
                            .items_center()
                            .child(div().flex_1().child(Input::new(ck_input)))
                            .child(
                                Button::new(btn_id)
                                    .outline()
                                    .small()
                                    .icon(IconName::Shield)
                                    .label(if is_quark { "保存夸克 Cookie" } else { "保存百度 Cookie" })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let res = if is_quark {
                                            let ck = this.quark_cookie_input.read(cx).value().to_string();
                                            this.controller.save_quark_cookie(&ck)
                                        } else {
                                            let ck = this.baidu_cookie_input.read(cx).value().to_string();
                                            this.controller.save_baidu_cookie(&ck)
                                        };
                                        match res {
                                            Ok(()) => this.notify_msg(
                                                format!("{} Cookie 已加密保存，直接点击下方「直接下载」即可", provider.label()),
                                                false,
                                                cx,
                                            ),
                                            Err(e) => this.notify_msg(format!("保存 Cookie 失败: {e}"), true, cx),
                                        }
                                    })),
                            ),
                    )
                }),
        )
        .child(
            v_flex()
                .id("share-items-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_1p5()
                .when(!has_rows, |el| {
                    el.child(
                        v_flex()
                            .py_12()
                            .items_center()
                            .justify_center()
                            .rounded_lg()
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("粘贴分享链接后点击「免登录解析」，解析出的文件可一键下载至 Rust / Aria2 / Motrix / Gopeed / IDM"),
                            ),
                    )
                })
                .children(item_rows),
        )
}

fn render_share_row(
    item: ShareFileItem,
    dark: bool,
    mat: GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> AnyElement {
    let id = SharedString::from(format!("sh-dl-{}-{}", item.provider.label(), item.file_id));
    let is_dir = item.is_dir;
    let has_direct = item.direct_url.is_some();
    let item_clone = item.clone();

    theme_glass::glass_row(dark, mat)
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            h_flex()
                .gap_2p5()
                .items_center()
                .min_w_0()
                .flex_1()
                .child(if is_dir {
                    IconName::Folder
                } else {
                    IconName::File
                })
                .child(div().text_sm().truncate().child(item.name))
                .when(item.size > 0, |el| {
                    el.child(Tag::secondary().child(format_bytes(item.size)))
                })
                .when(has_direct, |el| {
                    el.child(Tag::success().child("直链就绪"))
                }),
        )
        .child(if is_dir {
            Tag::secondary().outline().child("文件夹")
                .into_any_element()
        } else {
            Button::new(id)
                .primary()
                .small()
                .icon(IconName::Download)
                .label("直接下载")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.download_share_item_ui(item_clone.clone(), window, cx);
                }))
                .into_any_element()
        })
        .into_any_element()
}

fn tab_btn(
    id: &'static str,
    label: &'static str,
    target: NetdiskTab,
    current: NetdiskTab,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let active = target == current;
    Button::new(id)
        .small()
        .when(active, |b| b.primary())
        .when(!active, |b| b.ghost())
        .label(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.netdisk_tab = target;
            cx.notify();
        }))
}

fn render_quark(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let entries = app.quark_entries.clone();
    let loading = app.quark_loading;
    let stack = app.quark_dir_stack.clone();
    let dark = app.dark_mode;
    let mat = app.glass_material;

    v_flex()
        .flex_1()
        .min_h_0()
        .gap_3()
        .child(
            theme_glass::glass_card(dark, mat)
                .p_3p5()
                .gap_2p5()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().child(Input::new(&app.quark_cookie_input)))
                        .child(
                            Button::new("qk-save-ck")
                                .outline()
                                .small()
                                .icon(IconName::Shield)
                                .label("保存 Cookie")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let ck = this.quark_cookie_input.read(cx).value().to_string();
                                    match this.controller.save_quark_cookie(&ck) {
                                        Ok(()) => this.notify_msg("夸克 Cookie 已安全保存至系统凭据库", false, cx),
                                        Err(e) => this.notify_msg(format!("保存失败: {e}"), true, cx),
                                    }
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("目录 FID:"),
                        )
                        .child(div().w(px(220.)).child(Input::new(&app.quark_fid_input)))
                        .child(
                            Button::new("qk-refresh")
                                .primary()
                                .small()
                                .loading(loading)
                                .icon(IconName::RefreshCw)
                                .label("读取目录")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let fid = this.quark_fid_input.read(cx).value().to_string();
                                    let f = if fid.trim().is_empty() { "0".to_string() } else { fid.trim().to_string() };
                                    this.load_quark_dir(f, None, window, cx);
                                })),
                        )
                        .when(stack.len() > 1, |el| {
                            el.child(
                                Button::new("qk-up")
                                    .ghost()
                                    .small()
                                    .icon(IconName::ArrowUp)
                                    .label("返回上级")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        if this.quark_dir_stack.len() > 1 {
                                            this.quark_dir_stack.pop();
                                            let prev_fid = this
                                                .quark_dir_stack
                                                .last()
                                                .map(|(_, id)| id.clone())
                                                .unwrap_or_else(|| "0".to_string());
                                            this.load_quark_dir(prev_fid, None, window, cx);
                                        }
                                    })),
                            )
                        }),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("提示：仅使用本人合法登录的账号 Cookie，直链下载会自动透传 Cookie / Referer / User-Agent；也可直接使用浏览器 LinkSwift 脚本一键推送。"),
                ),
        )
        .child(render_entry_list(entries, true, dark, mat, cx))
}

fn render_baidu(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let entries = app.baidu_entries.clone();
    let loading = app.baidu_loading;
    let dark = app.dark_mode;
    let mat = app.glass_material;

    v_flex()
        .flex_1()
        .min_h_0()
        .gap_3()
        .child(
            theme_glass::glass_card(dark, mat)
                .p_3p5()
                .gap_2p5()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().flex_1().child(Input::new(&app.baidu_cookie_input)))
                        .child(
                            Button::new("bd-save-ck")
                                .outline()
                                .small()
                                .icon(IconName::Shield)
                                .label("保存 Cookie")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let ck = this.baidu_cookie_input.read(cx).value().to_string();
                                    match this.controller.save_baidu_cookie(&ck) {
                                        Ok(()) => this.notify_msg("百度 Cookie 已安全保存至系统凭据库", false, cx),
                                        Err(e) => this.notify_msg(format!("保存失败: {e}"), true, cx),
                                    }
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child("路径:"),
                        )
                        .child(div().w(px(260.)).child(Input::new(&app.baidu_dir_input)))
                        .child(
                            Button::new("bd-refresh")
                                .primary()
                                .small()
                                .loading(loading)
                                .icon(IconName::RefreshCw)
                                .label("读取目录")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let dir = this.baidu_dir_input.read(cx).value().to_string();
                                    let d = if dir.trim().is_empty() { "/".to_string() } else { dir.trim().to_string() };
                                    this.load_baidu_dir(d, window, cx);
                                })),
                        )
                        .child(
                            Button::new("bd-up")
                                .ghost()
                                .small()
                                .icon(IconName::ArrowUp)
                                .label("返回上级")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let cur = this.baidu_dir_input.read(cx).value().to_string();
                                    let parent = match cur.trim_end_matches('/').rsplit_once('/') {
                                        Some((p, _)) if !p.is_empty() => p.to_string(),
                                        _ => "/".to_string(),
                                    };
                                    this.load_baidu_dir(parent, window, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("提示：百度网盘非 SVIP 账号受服务端官方限速约束，本工具仅使用自有账号合法 API 获取直链，不做破解限速。"),
                ),
        )
        .child(render_entry_list(entries, false, dark, mat, cx))
}

fn render_github(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let mirrors = app.snapshot.config.github_mirrors.join(", ");
    theme_glass::glass_card(app.dark_mode, app.glass_material)
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child("GitHub Releases 双路多源加速"),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "自动并行拉取官方源（走代理）与镜像源（{mirrors}），并尝试自动读取 latest.yml 进行 SHA-512 校验。"
                )),
        )
        .child(
            h_flex()
                .gap_2()
                .child(div().flex_1().child(Input::new(&app.github_url_input)))
                .child(
                    Button::new("gh-go")
                        .primary()
                        .icon(IconName::Zap)
                        .label("解析并高速下载")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.resolve_and_download_github(window, cx);
                        })),
                ),
        )
}

fn render_entry_list(
    entries: Vec<NetdiskEntry>,
    is_quark: bool,
    dark: bool,
    mat: GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    v_flex()
        .id("netdisk-list")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .gap_1p5()
        .when(entries.is_empty(), |el| {
            el.child(
                theme_glass::glass_card(dark, mat)
                    .py_12()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("暂无文件记录，请配置 Cookie 后点击「读取目录」"),
                    ),
            )
        })
        .children(entries.into_iter().map(|entry| {
            let entry_id = entry.id.clone();
            let entry_name = entry.name.clone();
            let entry_path = entry.path.clone();
            let is_dir = entry.is_dir;
            theme_glass::glass_row(dark, mat)
                .items_center()
                .justify_between()
                .child(
                    h_flex()
                        .gap_2p5()
                        .items_center()
                        .min_w_0()
                        .flex_1()
                        .child(if is_dir {
                            IconName::Folder
                        } else {
                            IconName::File
                        })
                        .child(div().text_sm().truncate().child(entry.name))
                        .when(!is_dir, |el| {
                            el.child(Tag::secondary().child(format_bytes(entry.size)))
                        }),
                )
                .child(if is_dir {
                    Button::new(SharedString::from(format!("nd-open-{entry_id}")))
                        .ghost()
                        .small()
                        .label("打开")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if is_quark {
                                this.load_quark_dir(entry_id.clone(), Some(entry_name.clone()), window, cx);
                            } else {
                                this.load_baidu_dir(entry_path.clone(), window, cx);
                            }
                        }))
                } else {
                    Button::new(SharedString::from(format!("nd-dl-{entry_id}")))
                        .primary()
                        .small()
                        .icon(IconName::Download)
                        .label("解析下载")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if is_quark {
                                this.download_quark_file(entry_id.clone(), window, cx);
                            } else {
                                this.download_baidu_file(entry_id.clone(), window, cx);
                            }
                        }))
                })
        }))
}
