use crate::app::{MediaHubTab, Page, SwiftPullApp};
use crate::theme_glass;
use core_model::{
    DownloadRequest, RssFeedConfig, format_bytes, format_count_cn, format_duration_hms, new_task_id,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

pub fn render(app: &mut SwiftPullApp, cx: &mut Context<SwiftPullApp>) -> impl IntoElement {
    let tab = app.media_tab;
    let dark = app.dark_mode;
    let mat = app.glass_material;

    v_flex()
        .size_full()
        .gap_3()
        .child(
            theme_glass::glass_pill_bar(dark, mat)
                .child(tab_btn("mh-video", "视频 / 音频 (yt-dlp)", MediaHubTab::Video, tab, cx))
                .child(tab_btn("mh-sniff", "网页批量嗅探", MediaHubTab::Sniffer, tab, cx))
                .child(tab_btn("mh-bt", "BT 公共搜源", MediaHubTab::TorrentSearch, tab, cx))
                .child(tab_btn("mh-rss", "RSS 自动追更", MediaHubTab::Rss, tab, cx)),
        )
        .child(
            v_flex()
                .id("media-hub-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_3()
                .child(match tab {
                    MediaHubTab::Video => render_video_tab(app, dark, mat, cx).into_any_element(),
                    MediaHubTab::Sniffer => render_sniffer_tab(app, dark, mat, cx).into_any_element(),
                    MediaHubTab::TorrentSearch => {
                        render_torrent_search_tab(app, dark, mat, cx).into_any_element()
                    }
                    MediaHubTab::Rss => render_rss_tab(app, dark, mat, cx).into_any_element(),
                }),
        )
}

fn tab_btn(
    id: &'static str,
    label: &'static str,
    target: MediaHubTab,
    cur: MediaHubTab,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let active = target == cur;
    Button::new(id)
        .small()
        .when(active, |b| b.primary())
        .when(!active, |b| b.ghost())
        .label(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.media_tab = target;
            cx.notify();
        }))
}

fn render_video_tab(
    app: &mut SwiftPullApp,
    dark: bool,
    mat: core_model::GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let loading = app.media_loading;
    let embed_subs = app.media_embed_subs;
    let probe = app.media_probe.clone();
    let thumb_img = app.media_thumb_image.clone();

    v_flex()
        .w_full()
        .gap_3()
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("全平台视频 / 音频解析下载（无黑框托管 yt-dlp + 自动 FFmpeg 混流）"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("支持 Bilibili / 抖音（可直接粘贴整段口令，免 Cookie 1080P 无水印高速直下）/ YouTube / Vimeo 等 1000+ 站点；下载任务即时显示在「下载任务」"),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&app.media_url_input)))
                        .child(
                            Button::new("mh-probe-btn")
                                .primary()
                                .loading(loading)
                                .icon(IconName::Search)
                                .label("解析画质")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.probe_media_ui(window, cx);
                                })),
                        )
                        .child(
                            Button::new("mh-subs-toggle")
                                .small()
                                .when(embed_subs, |b| b.outline())
                                .when(!embed_subs, |b| b.ghost())
                                .label(if embed_subs { "内嵌字幕: 开" } else { "内嵌字幕: 关" })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.media_embed_subs = !this.media_embed_subs;
                                    cx.notify();
                                })),
                        ),
                ),
        )
        .when_some(probe, |el, res| {
            let url_for_dl = res.url.clone();
            let url_for_preview = res.url.clone();
            let url_for_copy = res.url.clone();
            let title_for_dl = res.title.clone();
            let mut meta_parts = vec![format!(
                "UP主/作者: {}",
                res.uploader.clone().unwrap_or_else(|| "未知".into())
            )];
            if let Some(d) = res.duration_secs {
                meta_parts.push(format!("时长: {}", format_duration_hms(d)));
            }
            if let Some(vc) = res.view_count {
                meta_parts.push(format!("热度/播放: {}", format_count_cn(vc)));
            }
            if let Some(dt) = res.upload_date.as_deref() {
                meta_parts.push(format!("发布: {dt}"));
            }
            let meta_line = meta_parts.join(" · ");
            let desc_opt = res.description.clone();
            el.child(
                theme_glass::glass_card(dark, mat)
                    .gap_2p5()
                    .child(
                        h_flex()
                            .w_full()
                            .items_start()
                            .justify_between()
                            .gap_3()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .items_start()
                                    .gap_3()
                                    .child(if let Some(img_arc) = thumb_img.clone() {
                                        div()
                                            .w(px(160.))
                                            .h(px(90.))
                                            .flex_shrink_0()
                                            .rounded(px(10.))
                                            .overflow_hidden()
                                            .border_1()
                                            .border_color(cx.theme().border)
                                            .child(
                                                img(img_arc)
                                                    .w(px(160.))
                                                    .h(px(90.))
                                                    .object_fit(ObjectFit::Cover),
                                            )
                                            .into_any_element()
                                    } else {
                                        div()
                                            .w(px(160.))
                                            .h(px(90.))
                                            .flex_shrink_0()
                                            .rounded(px(10.))
                                            .border_1()
                                            .border_color(cx.theme().border)
                                            .bg(cx.theme().secondary)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child("封面预览加载中"),
                                            )
                                            .into_any_element()
                                    })
                                    .child(
                                        v_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(res.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(meta_line),
                                            )
                                            .when_some(desc_opt, |v, desc| {
                                                v.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(cx.theme().muted_foreground)
                                                        .truncate()
                                                        .child(desc),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                v_flex()
                                    .flex_shrink_0()
                                    .gap_1p5()
                                    .child(
                                        Button::new("mh-vid-preview")
                                            .outline()
                                            .small()
                                            .icon(IconName::Globe)
                                            .label("浏览器预览")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.open_external_url(&url_for_preview);
                                                this.notify_msg("已在默认浏览器中打开原视频页面", false, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("mh-vid-copy")
                                            .ghost()
                                            .small()
                                            .icon(IconName::Copy)
                                            .label("复制链接")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    url_for_copy.clone(),
                                                ));
                                                this.notify_msg("已复制视频链接到剪贴板", false, cx);
                                            })),
                                    ),
                            ),
                    )
                    .children(res.formats.into_iter().enumerate().map(|(idx, fmt)| {
                        let fid = fmt.format_id.clone();
                        let flabel = if fmt.note.is_empty() {
                            fmt.resolution.clone()
                        } else {
                            format!("{} ({})", fmt.resolution, fmt.note)
                        };
                        let fext = fmt.ext.clone();
                        let direct_url = fmt.direct_url.clone();
                        let u = url_for_dl.clone();
                        let t = title_for_dl.clone();
                        let is_preset = idx < 4 || direct_url.is_some();
                        theme_glass::glass_row(dark, mat)
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        if is_preset {
                                            Tag::primary().child(fmt.resolution.clone())
                                        } else {
                                            Tag::secondary().child(fmt.resolution.clone())
                                        },
                                    )
                                    .child(Tag::secondary().outline().child(fmt.ext.to_ascii_uppercase()))
                                    .when(!fmt.stream_kind.is_empty(), |r| {
                                        r.child(Tag::info().outline().child(fmt.stream_kind.clone()))
                                    })
                                    .when(!fmt.note.is_empty(), |r| {
                                        r.child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .truncate()
                                                .child(fmt.note.clone()),
                                        )
                                    })
                                    .when_some(fmt.filesize, |r, sz| {
                                        r.child(
                                            div()
                                                .text_xs()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(cx.theme().muted_foreground)
                                                .child(format_bytes(sz)),
                                        )
                                    }),
                            )
                            .child(
                                Button::new(SharedString::from(format!("mh-dl-fmt-{idx}")))
                                    .when(idx == 0, |b| b.primary())
                                    .when(idx != 0, |b| b.outline())
                                    .small()
                                    .icon(IconName::Download)
                                    .label("下载此格式")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.download_media_format_ui(
                                            u.clone(),
                                            t.clone(),
                                            fid.clone(),
                                            flabel.clone(),
                                            fext.clone(),
                                            direct_url.clone(),
                                            cx,
                                        );
                                    })),
                            )
                    })),
            )
        })
}

fn render_sniffer_tab(
    app: &mut SwiftPullApp,
    dark: bool,
    mat: core_model::GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let loading = app.sniff_loading;
    let results = app.sniffed_items.clone();
    let count = results.len();

    v_flex()
        .w_full()
        .gap_3()
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("网页资源批量嗅探器（类似 JDownloader Link Grabber）"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("粘贴任意发布页、开源镜像目录或资源网页，自动抓取页面中所有安装包、压缩包、模型权重、视频、.m3u8、磁力与 .torrent 链接"),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&app.sniff_url_input)))
                        .child(
                            Button::new("mh-sniff-go")
                                .primary()
                                .loading(loading)
                                .icon(IconName::Globe)
                                .label("开始嗅探")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.sniff_page_ui(window, cx);
                                })),
                        )
                        .when(count > 0, |el| {
                            el.child(
                                Button::new("mh-sniff-all")
                                    .outline()
                                    .icon(IconName::Download)
                                    .label(format!("一键全部下载 ({count})"))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let cfg = this.controller.config();
                                        let mut added = 0usize;
                                        for item in &this.sniffed_items {
                                            let mut req = DownloadRequest::new(
                                                item.url.clone(),
                                                cfg.default_save_dir.clone(),
                                            );
                                            req.filename = Some(item.filename.clone());
                                            req.threads = cfg.default_threads;
                                            if this.controller.submit_task(req).is_ok() {
                                                added += 1;
                                            }
                                        }
                                        this.snapshot = this.controller.snapshot();
                                        this.notify_msg(format!("已批量入队 {added} 个嗅探资源"), false, cx);
                                    })),
                            )
                        }),
                ),
        )
        .when(count > 0, |el| {
            el.child(
                theme_glass::glass_card(dark, mat)
                    .gap_2()
                    .children(results.into_iter().enumerate().map(|(i, item)| {
                        let url = item.url.clone();
                        let fname = item.filename.clone();
                        theme_glass::glass_row(dark, mat)
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                h_flex()
                                    .min_w_0()
                                    .flex_1()
                                    .gap_2()
                                    .items_center()
                                    .child(Tag::info().outline().child(item.category.label()))
                                    .child(div().text_xs().truncate().child(item.filename)),
                            )
                            .child(
                                Button::new(SharedString::from(format!("snf-dl-{i}")))
                                    .ghost()
                                    .small()
                                    .icon(IconName::Download)
                                    .label("下载")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let cfg = this.controller.config();
                                        let mut req =
                                            DownloadRequest::new(url.clone(), cfg.default_save_dir);
                                        req.filename = Some(fname.clone());
                                        req.threads = cfg.default_threads;
                                        let _ = this.controller.submit_task(req);
                                        this.snapshot = this.controller.snapshot();
                                        this.notify_msg(format!("已入队: {fname}"), false, cx);
                                    })),
                            )
                    })),
            )
        })
}

fn render_torrent_search_tab(
    app: &mut SwiftPullApp,
    dark: bool,
    mat: core_model::GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let loading = app.bt_search_loading;
    let items = app.bt_search_results.clone();
    let last_query = app.bt_search_last_query.clone();

    v_flex()
        .w_full()
        .gap_3()
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2p5()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("内置 BT 多源公共种子搜源（Nyaa + APIBay 聚合）"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child("自动按关键词严格过滤相关性（屏蔽无关热榜干扰），支持浏览器预览详情、复制磁力与一键加入「下载任务」"),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&app.bt_search_input)))
                        .child(
                            Button::new("mh-bt-go")
                                .primary()
                                .loading(loading)
                                .icon(IconName::Search)
                                .label("搜索资源")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.search_torrents_ui(window, cx);
                                })),
                        ),
                ),
        )
        .when(!loading && items.is_empty() && !last_query.is_empty(), |el| {
            el.child(
                theme_glass::glass_card(dark, mat)
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(format!("未找到与「{last_query}」严格匹配的公开 BT 种子")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("已自动屏蔽无关英文热榜结果。提示：中文番剧/国漫推荐用简体或繁体原名（如「剑来」「凡人修仙传」），影视/软件可尝试英文原名；若网络无法访问 Nyaa，请在系统设置开启代理。"),
                    ),
            )
        })
        .when(!items.is_empty(), |el| {
            el.child(
                theme_glass::glass_card(dark, mat)
                    .gap_2()
                    .children(items.into_iter().take(40).enumerate().map(|(i, item)| {
                        let mag = item.magnet.clone();
                        let mag_copy = item.magnet.clone();
                        let title = item.title.clone();
                        let page_url = item.page_url.clone();
                        let short_hash: String = item.info_hash.chars().take(8).collect();
                        let mut detail_parts = vec![
                            format_bytes(item.size_bytes),
                            format!("下载 {}", item.leechers),
                        ];
                        if !item.published_at.is_empty() {
                            detail_parts.push(item.published_at.clone());
                        }
                        if !short_hash.is_empty() {
                            detail_parts.push(format!("#{short_hash}"));
                        }
                        let detail_line = detail_parts.join(" · ");
                        theme_glass::glass_row(dark, mat)
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(
                                v_flex()
                                    .min_w_0()
                                    .flex_1()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .truncate()
                                            .child(item.title),
                                    )
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .items_center()
                                            .child(Tag::info().outline().child(item.source.clone()))
                                            .when(!item.category.is_empty(), |r| {
                                                r.child(Tag::secondary().outline().child(item.category.clone()))
                                            })
                                            .child(if item.seeders >= 10 {
                                                Tag::success().child(format!("做种 {}", item.seeders))
                                            } else if item.seeders >= 1 {
                                                Tag::info().child(format!("做种 {}", item.seeders))
                                            } else {
                                                Tag::danger().outline().child("做种 0")
                                            })
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(cx.theme().muted_foreground)
                                                    .child(detail_line),
                                            ),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .gap_1p5()
                                    .when_some(page_url, |r, p_url| {
                                        r.child(
                                            Button::new(SharedString::from(format!("bts-prev-{i}")))
                                                .ghost()
                                                .small()
                                                .icon(IconName::Globe)
                                                .label("预览")
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.open_external_url(&p_url);
                                                    this.notify_msg("已在浏览器打开种子详情页预览", false, cx);
                                                })),
                                        )
                                    })
                                    .child(
                                        Button::new(SharedString::from(format!("bts-copy-{i}")))
                                            .ghost()
                                            .small()
                                            .icon(IconName::Copy)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    mag_copy.clone(),
                                                ));
                                                this.notify_msg("已复制磁力链接", false, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new(SharedString::from(format!("bts-dl-{i}")))
                                            .outline()
                                            .small()
                                            .icon(IconName::Magnet)
                                            .label("磁力下载")
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                let cfg = this.controller.config();
                                                let mut req = DownloadRequest::new(
                                                    mag.clone(),
                                                    cfg.default_save_dir,
                                                );
                                                req.filename = Some(core_model::sanitize_filename(&title));
                                                match this.controller.submit_task(req) {
                                                    Ok(_) => {
                                                        this.snapshot = this.controller.snapshot();
                                                        this.switch_page(Page::Downloads, cx);
                                                        this.notify_msg(
                                                            "已添加磁力任务至「下载任务」（内置 Aria2 调度）",
                                                            false,
                                                            cx,
                                                        );
                                                    }
                                                    Err(e) => {
                                                        this.notify_msg(
                                                            format!("添加磁力任务失败: {e}"),
                                                            true,
                                                            cx,
                                                        );
                                                    }
                                                }
                                            })),
                                    ),
                            )
                    })),
            )
        })
}

fn render_rss_tab(
    app: &mut SwiftPullApp,
    dark: bool,
    mat: core_model::GlassMaterial,
    cx: &mut Context<SwiftPullApp>,
) -> impl IntoElement {
    let feeds = app.snapshot.config.rss_feeds.clone();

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
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("RSS 自动追更订阅"),
                        )
                        .child(
                            Button::new("rss-check-now")
                                .outline()
                                .small()
                                .icon(IconName::RefreshCw)
                                .label("立即检查全部订阅")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.check_rss_ui(window, cx);
                                })),
                        ),
                )
                .child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&app.rss_url_input)))
                        .child(div().w(px(180.)).child(Input::new(&app.rss_keyword_input)))
                        .child(
                            Button::new("rss-add")
                                .primary()
                                .icon(IconName::Plus)
                                .label("添加订阅")
                                .on_click(cx.listener(|this, _, window, cx| {
                                    let url = this.rss_url_input.read(cx).value().to_string().trim().to_string();
                                    let kw = this.rss_keyword_input.read(cx).value().to_string().trim().to_string();
                                    if url.is_empty() {
                                        this.notify_msg("请输入有效的 RSS 订阅链接", true, cx);
                                        return;
                                    }
                                    let mut cfg = this.controller.config();
                                    cfg.rss_feeds.push(RssFeedConfig {
                                        id: new_task_id(),
                                        name: url.clone(),
                                        url,
                                        keyword_filter: kw,
                                        save_dir: None,
                                        enabled: true,
                                    });
                                    let _ = this.controller.save_config(cfg);
                                    this.rss_url_input.update(cx, |s, cx| s.set_value("", window, cx));
                                    this.rss_keyword_input.update(cx, |s, cx| s.set_value("", window, cx));
                                    this.snapshot = this.controller.snapshot();
                                    this.notify_msg("已添加 RSS 订阅源", false, cx);
                                })),
                        ),
                ),
        )
        .child(
            theme_glass::glass_card(dark, mat)
                .gap_2()
                .when(feeds.is_empty(), |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("暂无 RSS 订阅源，添加后支持正则关键字过滤并自动入队下载"),
                    )
                })
                .children(feeds.into_iter().enumerate().map(|(i, feed)| {
                    let fid = feed.id.clone();
                    theme_glass::glass_row(dark, mat)
                        .items_center()
                        .justify_between()
                        .child(
                            v_flex()
                                .min_w_0()
                                .flex_1()
                                .gap_0p5()
                                .child(div().text_xs().font_weight(FontWeight::MEDIUM).truncate().child(feed.url))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(if feed.keyword_filter.is_empty() {
                                            "关键字: 全部匹配".to_string()
                                        } else {
                                            format!("正则过滤: {}", feed.keyword_filter)
                                        }),
                                ),
                        )
                        .child(
                            Button::new(SharedString::from(format!("rss-del-{i}")))
                                .ghost()
                                .small()
                                .icon(IconName::Trash)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let mut cfg = this.controller.config();
                                    cfg.rss_feeds.retain(|f| f.id != fid);
                                    let _ = this.controller.save_config(cfg);
                                    this.snapshot = this.controller.snapshot();
                                    this.notify_msg("已移除 RSS 订阅", false, cx);
                                })),
                        )
                })),
        )
}
