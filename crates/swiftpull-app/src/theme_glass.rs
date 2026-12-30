use core_model::{GlassMaterial, TaskCategory, TaskStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;
use std::time::Duration;

pub fn to_window_background(material: GlassMaterial) -> WindowBackgroundAppearance {
    match material {
        GlassMaterial::LiquidGlass => WindowBackgroundAppearance::Blurred,
        GlassMaterial::Mica => WindowBackgroundAppearance::MicaBackdrop,
        GlassMaterial::Opaque => WindowBackgroundAppearance::Opaque,
    }
}

pub struct GlassTokens {
    pub window_bg: Background,
    pub sidebar_bg: Background,
    pub card_bg: Background,
    pub card_hover_bg: Hsla,
    pub well_bg: Hsla,
    pub pill_bar_bg: Hsla,
    pub border: Hsla,
    pub border_strong: Hsla,
    pub border_active: Hsla,
    pub accent_start: Hsla,
    pub accent_end: Hsla,
    pub active_nav_bg: Background,
    pub card_shadows: Vec<BoxShadow>,
    pub floating_shadows: Vec<BoxShadow>,
    pub glow_shadow: Vec<BoxShadow>,
}

#[inline]
fn col(hex_rgba: u32) -> Hsla {
    Hsla::from(rgba(hex_rgba))
}

/// Precision Obsidian Titanium Glass palette (dark) & Porcelain Architectural Glass (light).
/// Avoids garish neon gradients in favor of calm depth, crisp 1px specular rims, and high contrast.
pub fn tokens(dark: bool, material: GlassMaterial) -> GlassTokens {
    let translucent = !matches!(material, GlassMaterial::Opaque);
    if dark {
        let window_bg = if translucent {
            linear_gradient(
                155.0,
                linear_color_stop(col(0x090c12d8), 0.0),
                linear_color_stop(col(0x0d121be2), 1.0),
            )
        } else {
            linear_gradient(
                155.0,
                linear_color_stop(col(0x090c12ff), 0.0),
                linear_color_stop(col(0x0d121bff), 1.0),
            )
        };
        let sidebar_bg = linear_gradient(
            180.0,
            linear_color_stop(col(if translucent { 0x121824b8 } else { 0x101621ff }), 0.0),
            linear_color_stop(col(if translucent { 0x0c111aa6 } else { 0x0c1018ff }), 1.0),
        );
        let card_bg = linear_gradient(
            170.0,
            linear_color_stop(col(if translucent { 0x161d2ba4 } else { 0x141b28ff }), 0.0),
            linear_color_stop(col(if translucent { 0x10152090 } else { 0x10151fff }), 1.0),
        );
        let active_nav_bg = linear_gradient(
            135.0,
            linear_color_stop(col(0x38bdf824), 0.0),
            linear_color_stop(col(0x6366f11c), 1.0),
        );
        let inset_rim = BoxShadow {
            color: col(0xffffff1a),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.),
            spread_radius: px(0.),
            inset: true,
        };
        let drop_soft = BoxShadow {
            color: col(0x00000050),
            offset: point(px(0.), px(8.)),
            blur_radius: px(24.),
            spread_radius: px(-8.),
            inset: false,
        };
        let drop_deep = BoxShadow {
            color: col(0x00000068),
            offset: point(px(0.), px(14.)),
            blur_radius: px(36.),
            spread_radius: px(-10.),
            inset: false,
        };
        let glow_shadow = vec![
            BoxShadow {
                color: col(0xffffff2c),
                offset: point(px(0.), px(1.)),
                blur_radius: px(1.),
                spread_radius: px(0.),
                inset: true,
            },
            BoxShadow {
                color: col(0x38bdf844),
                offset: point(px(0.), px(4.)),
                blur_radius: px(16.),
                spread_radius: px(-4.),
                inset: false,
            },
        ];

        GlassTokens {
            window_bg,
            sidebar_bg,
            card_bg,
            card_hover_bg: col(if translucent { 0x1e283ab8 } else { 0x1a2333ff }),
            well_bg: col(if translucent { 0x0a0f187a } else { 0x0b1019ff }),
            pill_bar_bg: col(if translucent { 0x0f141e94 } else { 0x0e131dff }),
            border: col(0xffffff16),
            border_strong: col(0x7dd3fc42),
            border_active: col(0x38bdf860),
            accent_start: col(0x38bdf8ff),
            accent_end: col(0x6366f1ff),
            active_nav_bg,
            card_shadows: vec![inset_rim.clone(), drop_soft],
            floating_shadows: vec![inset_rim, drop_deep],
            glow_shadow,
        }
    } else {
        let window_bg = if translucent {
            linear_gradient(
                155.0,
                linear_color_stop(col(0xf4f6facc), 0.0),
                linear_color_stop(col(0xe9eef5d8), 1.0),
            )
        } else {
            linear_gradient(
                155.0,
                linear_color_stop(col(0xf5f7faff), 0.0),
                linear_color_stop(col(0xe9eef5ff), 1.0),
            )
        };
        let sidebar_bg = linear_gradient(
            180.0,
            linear_color_stop(col(if translucent { 0xffffffcc } else { 0xffffffff }), 0.0),
            linear_color_stop(col(if translucent { 0xf4f7fbb8 } else { 0xf5f8fcff }), 1.0),
        );
        let card_bg = linear_gradient(
            170.0,
            linear_color_stop(col(if translucent { 0xffffffc2 } else { 0xffffffff }), 0.0),
            linear_color_stop(col(if translucent { 0xf8fafdb0 } else { 0xf8fafdff }), 1.0),
        );
        let active_nav_bg = linear_gradient(
            135.0,
            linear_color_stop(col(0x0ea5e91c), 0.0),
            linear_color_stop(col(0x4f46e516), 1.0),
        );
        let inset_rim = BoxShadow {
            color: col(0xfffffff2),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.),
            spread_radius: px(0.),
            inset: true,
        };
        let drop_soft = BoxShadow {
            color: col(0x0f172a12),
            offset: point(px(0.), px(8.)),
            blur_radius: px(24.),
            spread_radius: px(-8.),
            inset: false,
        };
        let drop_deep = BoxShadow {
            color: col(0x0f172a1c),
            offset: point(px(0.), px(14.)),
            blur_radius: px(32.),
            spread_radius: px(-10.),
            inset: false,
        };
        let glow_shadow = vec![
            BoxShadow {
                color: col(0xffffff99),
                offset: point(px(0.), px(1.)),
                blur_radius: px(1.),
                spread_radius: px(0.),
                inset: true,
            },
            BoxShadow {
                color: col(0x0284c738),
                offset: point(px(0.), px(4.)),
                blur_radius: px(14.),
                spread_radius: px(-3.),
                inset: false,
            },
        ];

        GlassTokens {
            window_bg,
            sidebar_bg,
            card_bg,
            card_hover_bg: col(if translucent { 0xffffffdc } else { 0xf2f6fbff }),
            well_bg: col(if translucent { 0xe2e8f066 } else { 0xedf2f7ff }),
            pill_bar_bg: col(if translucent { 0xffffffaa } else { 0xeef2f6ff }),
            border: col(0x0f172a14),
            border_strong: col(0x0284c740),
            border_active: col(0x0ea5e95c),
            accent_start: col(0x0ea5e9ff),
            accent_end: col(0x4f46e5ff),
            active_nav_bg,
            card_shadows: vec![inset_rim.clone(), drop_soft],
            floating_shadows: vec![inset_rim, drop_deep],
            glow_shadow,
        }
    }
}

pub fn glass_card(dark: bool, material: GlassMaterial) -> Div {
    let t = tokens(dark, material);
    v_flex()
        .p_4()
        .gap_3()
        .rounded_2xl()
        .border_1()
        .border_color(t.border)
        .bg(t.card_bg)
        .shadow(t.card_shadows)
}

pub fn glass_row(dark: bool, material: GlassMaterial) -> Div {
    let t = tokens(dark, material);
    h_flex()
        .w_full()
        .px_3p5()
        .py_2p5()
        .rounded_xl()
        .border_1()
        .border_color(t.border)
        .bg(t.card_bg)
        .shadow(vec![BoxShadow {
            color: col(if dark { 0xffffff18 } else { 0xffffffcc }),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.),
            spread_radius: px(0.),
            inset: true,
        }])
        .hover(move |s| s.border_color(t.border_strong).bg(t.card_hover_bg))
}

pub fn glass_well(dark: bool, material: GlassMaterial) -> Div {
    let t = tokens(dark, material);
    v_flex()
        .p_3()
        .gap_1p5()
        .rounded_xl()
        .border_1()
        .border_color(t.border)
        .bg(t.well_bg)
}

pub fn glass_pill_bar(dark: bool, material: GlassMaterial) -> Div {
    let t = tokens(dark, material);
    h_flex()
        .p_1()
        .gap_1()
        .rounded_full()
        .border_1()
        .border_color(t.border)
        .bg(t.pill_bar_bg)
        .shadow(vec![BoxShadow {
            color: col(if dark { 0xffffff14 } else { 0xffffffdd }),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.),
            spread_radius: px(0.),
            inset: true,
        }])
}

/// Restrained atmospheric light orbs (low saturation, broad soft diffusion).
pub fn render_ambient_orbs(dark: bool, material: GlassMaterial) -> AnyElement {
    let alpha_scale = match (dark, material) {
        (true, GlassMaterial::Opaque) => 0.40f32,
        (true, _) => 0.85,
        (false, GlassMaterial::Opaque) => 0.35,
        (false, _) => 0.75,
    };
    let orb1_color = col(if dark { 0x38bdf818 } else { 0x38bdf818 });
    let orb2_color = col(if dark { 0x6366f11c } else { 0x6366f116 });
    let orb3_color = col(if dark { 0x0ea5e914 } else { 0x10b98114 });

    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .w(px(300.))
                .h(px(300.))
                .rounded_full()
                .bg(rgba(0x00000001))
                .shadow(vec![BoxShadow {
                    color: orb1_color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(180.),
                    spread_radius: px(85.),
                    inset: false,
                }])
                .with_animation(
                    "ambient-orb-1",
                    Animation::new(Duration::from_secs(12))
                        .repeat_synced()
                        .with_easing(pulsating_between(0.0, 1.0))
                        .with_max_fps(20.0),
                    move |el, p| {
                        el.left(px(-80.0 + p * 64.0))
                            .top(px(-60.0 + p * 40.0))
                            .opacity((0.65 + 0.35 * p) * alpha_scale)
                    },
                ),
        )
        .child(
            div()
                .absolute()
                .w(px(280.))
                .h(px(280.))
                .rounded_full()
                .bg(rgba(0x00000001))
                .shadow(vec![BoxShadow {
                    color: orb2_color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(180.),
                    spread_radius: px(85.),
                    inset: false,
                }])
                .with_animation(
                    "ambient-orb-2",
                    Animation::new(Duration::from_secs(14))
                        .repeat_synced()
                        .with_easing(pulsating_between(0.0, 1.0))
                        .with_max_fps(20.0),
                    move |el, p| {
                        el.right(px(-60.0 + (1.0 - p) * 56.0))
                            .bottom(px(-80.0 + p * 48.0))
                            .opacity((0.60 + 0.40 * (1.0 - p)) * alpha_scale)
                    },
                ),
        )
        .child(
            div()
                .absolute()
                .w(px(240.))
                .h(px(240.))
                .rounded_full()
                .bg(rgba(0x00000001))
                .shadow(vec![BoxShadow {
                    color: orb3_color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(170.),
                    spread_radius: px(75.),
                    inset: false,
                }])
                .with_animation(
                    "ambient-orb-3",
                    Animation::new(Duration::from_secs(16))
                        .repeat_synced()
                        .with_easing(pulsating_between(0.0, 1.0))
                        .with_max_fps(20.0),
                    move |el, p| {
                        el.left(px(460.0 + (0.5 - p) * 80.0))
                            .top(px(200.0 + p * 52.0))
                            .opacity((0.50 + 0.40 * p) * alpha_scale)
                    },
                ),
        )
        .into_any_element()
}

pub fn render_pulse_dot(id: impl Into<ElementId>, color: Hsla, active: bool) -> AnyElement {
    let halo = BoxShadow {
        color: color.opacity(0.55),
        offset: point(px(0.), px(0.)),
        blur_radius: px(8.),
        spread_radius: px(1.),
        inset: false,
    };
    let dot = div()
        .w(px(7.))
        .h(px(7.))
        .rounded_full()
        .flex_shrink_0()
        .bg(color)
        .shadow(vec![halo]);

    if active {
        dot.with_animation(
            id,
            Animation::new(Duration::from_millis(1800))
                .repeat_synced()
                .with_easing(pulsating_between(0.42, 1.0))
                .with_max_fps(20.0),
            |el, alpha| el.opacity(alpha),
        )
        .into_any_element()
    } else {
        dot.opacity(0.70).into_any_element()
    }
}

/// Vector category squircle badge (zero emoji).
pub fn render_category_badge(category: TaskCategory, dark: bool) -> AnyElement {
    let (icon, accent_hex, tint_hex) = match category {
        TaskCategory::Software => (
            IconName::Package,
            0x38bdf8ff,
            if dark { 0x38bdf822 } else { 0x0ea5e91c },
        ),
        TaskCategory::Video => (
            IconName::Film,
            0xa78bffff,
            if dark { 0x8b5cf624 } else { 0x7c3aed1a },
        ),
        TaskCategory::Audio => (
            IconName::Music,
            0x34d399ff,
            if dark { 0x10b98122 } else { 0x0596691a },
        ),
        TaskCategory::Archive => (
            IconName::FileArchive,
            0xfbbf24ff,
            if dark { 0xf59e0b22 } else { 0xd977061a },
        ),
        TaskCategory::Document => (
            IconName::FileText,
            0x60a5faff,
            if dark { 0x3b82f622 } else { 0x2563eb1a },
        ),
        TaskCategory::Image => (
            IconName::Image,
            0xf472b6ff,
            if dark { 0xec489922 } else { 0xdb27771a },
        ),
        TaskCategory::DiskImage => (
            IconName::HardDrive,
            0x2dd4bfff,
            if dark { 0x14b8a622 } else { 0x0d94881a },
        ),
        TaskCategory::Torrent => (
            IconName::Magnet,
            0x818cf8ff,
            if dark { 0x6366f128 } else { 0x4f46e51c },
        ),
        TaskCategory::Other => (
            IconName::File,
            0x94a3b8ff,
            if dark { 0x94a3b81f } else { 0x64748b1a },
        ),
    };
    let fg = col(accent_hex);
    div()
        .w(px(36.))
        .h(px(36.))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded_xl()
        .border_1()
        .border_color(fg.opacity(0.28))
        .bg(col(tint_hex))
        .text_color(fg)
        .shadow(vec![BoxShadow {
            color: col(if dark { 0xffffff1c } else { 0xffffffcc }),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.),
            spread_radius: px(0.),
            inset: true,
        }])
        .child(icon)
        .into_any_element()
}

/// Compact architectural throughput sparkline (last 20 rolling 1s samples).
pub fn render_speed_sparkline(history: &[u64], dark: bool, height_px: f32) -> AnyElement {
    let take = 20usize;
    let slice = if history.len() > take {
        &history[history.len() - take..]
    } else {
        history
    };
    let max_val = slice.iter().copied().max().unwrap_or(0).max(1);
    let pad = take.saturating_sub(slice.len());
    let idle_col = col(if dark { 0xffffff18 } else { 0x0f172a16 });
    let active_low = col(if dark { 0x38bdf866 } else { 0x0ea5e958 });
    let active_high = col(if dark { 0x38bdf8e8 } else { 0x0284c7e0 });

    let mut bars = Vec::with_capacity(take);
    for _ in 0..pad {
        bars.push(div().w(px(3.)).h(px(2.)).rounded_full().bg(idle_col));
    }
    for &v in slice {
        let ratio = (v as f32 / max_val as f32).clamp(0.0, 1.0);
        let h = if v == 0 {
            2.0
        } else {
            (ratio * height_px).max(3.5)
        };
        let c = if v == 0 {
            idle_col
        } else if ratio > 0.55 {
            active_high
        } else {
            active_low
        };
        bars.push(div().w(px(3.)).h(px(h)).rounded_full().bg(c));
    }

    h_flex()
        .h(px(height_px))
        .gap(px(2.))
        .items_end()
        .flex_shrink_0()
        .children(bars)
        .into_any_element()
}

/// Steam-inspired dual-channel per-task telemetry graph:
/// Cyan vertical bars = live network rate; Emerald floating ticks = live disk write rate.
pub fn render_steam_telemetry_graph(
    net_history: &[u64],
    disk_history: &[u64],
    dark: bool,
) -> AnyElement {
    let slots = 24usize;
    let chart_h = 30.0f32;
    let max_net = net_history.iter().copied().max().unwrap_or(0);
    let max_disk = disk_history.iter().copied().max().unwrap_or(0);
    let scale = max_net.max(max_disk).max(64 * 1024) as f32;

    let bg = col(if dark { 0x070b148a } else { 0xe2e8f080 });
    let border = col(if dark { 0xffffff14 } else { 0x0f172a14 });
    let grid_line = col(if dark { 0xffffff0e } else { 0x0f172a0e });
    let idle_bar = col(if dark { 0xffffff12 } else { 0x0f172a12 });
    let net_low = col(if dark { 0x38bdf855 } else { 0x0ea5e952 });
    let net_high = col(if dark { 0x38bdf8d8 } else { 0x0284c7d8 });
    let disk_col = col(if dark { 0x34d399ff } else { 0x059669ff });

    let net_offset = slots.saturating_sub(net_history.len());
    let disk_offset = slots.saturating_sub(disk_history.len());

    let mut cols = Vec::with_capacity(slots);
    for i in 0..slots {
        let nv = if i >= net_offset {
            let idx = i - net_offset;
            let start = net_history.len().saturating_sub(slots);
            net_history.get(start + idx).copied().unwrap_or(0)
        } else {
            0
        };
        let dv = if i >= disk_offset {
            let idx = i - disk_offset;
            let start = disk_history.len().saturating_sub(slots);
            disk_history.get(start + idx).copied().unwrap_or(0)
        } else {
            0
        };

        let n_ratio = (nv as f32 / scale).clamp(0.0, 1.0);
        let d_ratio = (dv as f32 / scale).clamp(0.0, 1.0);
        let bar_h = if nv == 0 {
            2.0
        } else {
            (n_ratio * chart_h).max(3.5)
        };
        let bar_col = if nv == 0 {
            idle_bar
        } else if n_ratio > 0.55 {
            net_high
        } else {
            net_low
        };

        let mut slot = div()
            .relative()
            .w(px(5.))
            .h(px(chart_h))
            .flex()
            .items_end()
            .child(div().w_full().h(px(bar_h)).rounded_t_sm().bg(bar_col));

        if dv > 0 {
            let tick_bottom = (d_ratio * (chart_h - 3.0)).clamp(1.0, chart_h - 3.0);
            slot = slot.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom(px(tick_bottom))
                    .h(px(2.5))
                    .rounded_full()
                    .bg(disk_col),
            );
        }
        cols.push(slot);
    }

    div()
        .relative()
        .px_2()
        .py_1()
        .rounded_lg()
        .border_1()
        .border_color(border)
        .bg(bg)
        .flex_shrink_0()
        // subtle horizontal 50% reference line
        .child(
            div()
                .absolute()
                .left_1()
                .right_1()
                .top(px(chart_h * 0.5 + 4.0))
                .h(px(1.))
                .bg(grid_line),
        )
        .child(h_flex().gap(px(2.)).items_end().children(cols))
        .into_any_element()
}

pub fn render_liquid_progress(
    id_prefix: &str,
    pct: f32,
    status: TaskStatus,
    is_indeterminate: bool,
    dark: bool,
) -> AnyElement {
    let ratio = (pct / 100.0).clamp(0.0, 1.0);
    let track_bg = col(if dark { 0x070b1499 } else { 0xcbd5e170 });
    let track_border = col(if dark { 0xffffff14 } else { 0xffffffcc });

    let inner_rim = BoxShadow {
        color: col(0xffffff4a),
        offset: point(px(0.), px(1.)),
        blur_radius: px(1.),
        spread_radius: px(0.),
        inset: true,
    };

    let mut track = div()
        .relative()
        .w_full()
        .h(px(7.))
        .rounded_full()
        .overflow_hidden()
        .border_1()
        .border_color(track_border)
        .bg(track_bg)
        .shadow(vec![BoxShadow {
            color: col(if dark { 0x00000058 } else { 0x0f172a12 }),
            offset: point(px(0.), px(1.)),
            blur_radius: px(2.),
            spread_radius: px(0.),
            inset: true,
        }]);

    if is_indeterminate {
        let scan_id = SharedString::from(format!("scan-{id_prefix}"));
        let scanner = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(gpui_kit::relative(0.32))
            .rounded_full()
            .bg(linear_gradient(
                90.0,
                linear_color_stop(col(0x38bdf800), 0.0),
                linear_color_stop(col(0x38bdf8ee), 0.55),
            ))
            .with_animation(
                scan_id,
                Animation::new(Duration::from_millis(1400))
                    .repeat()
                    .with_easing(ease_in_out)
                    .with_max_fps(30.0),
                |el, t| el.left(gpui_kit::relative(t * 1.25 - 0.30)),
            );
        track = track.child(scanner);
        return track.into_any_element();
    }

    if status == TaskStatus::Queued {
        let q_id = SharedString::from(format!("queued-{id_prefix}"));
        let bar = div()
            .w(gpui_kit::relative(0.28))
            .h_full()
            .rounded_full()
            .bg(col(0xf59e0b88))
            .with_animation(
                q_id,
                Animation::new(Duration::from_millis(2200))
                    .repeat_synced()
                    .with_easing(pulsating_between(0.35, 0.90))
                    .with_max_fps(20.0),
                |el, a| el.opacity(a),
            );
        track = track.child(bar);
        return track.into_any_element();
    }

    let fill_bg = match status {
        TaskStatus::Completed => linear_gradient(
            90.0,
            linear_color_stop(col(0x10b981ff), 0.0),
            linear_color_stop(col(0x34d399ff), 1.0),
        ),
        TaskStatus::Failed => linear_gradient(
            90.0,
            linear_color_stop(col(0xf43f5eff), 0.0),
            linear_color_stop(col(0xef4444ff), 1.0),
        ),
        TaskStatus::Downloading | TaskStatus::Probing | TaskStatus::Verifying => linear_gradient(
            90.0,
            linear_color_stop(col(0x38bdf8ff), 0.0),
            linear_color_stop(col(0x6366f1ff), 1.0),
        ),
        _ => linear_gradient(
            90.0,
            linear_color_stop(col(0x64748bff), 0.0),
            linear_color_stop(col(0x94a3b8ff), 1.0),
        ),
    };

    let mut fill = div()
        .relative()
        .h_full()
        .rounded_full()
        .overflow_hidden()
        .bg(fill_bg)
        .shadow(vec![inner_rim]);
    fill = if ratio <= 0.001 {
        fill.w(px(0.))
    } else {
        fill.w(gpui_kit::relative(ratio))
    };

    if status == TaskStatus::Downloading && pct > 0.5 {
        let shimmer_id = SharedString::from(format!("shimmer-{id_prefix}"));
        let shimmer = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(80.))
            .bg(linear_gradient(
                90.0,
                linear_color_stop(col(0xffffff00), 0.0),
                linear_color_stop(col(0xffffff52), 1.0),
            ))
            .with_animation(
                shimmer_id,
                Animation::new(Duration::from_millis(1600))
                    .repeat()
                    .with_easing(ease_in_out)
                    .with_max_fps(30.0),
                |el, t| el.left(gpui_kit::relative(t * 1.15 - 0.2)),
            );
        fill = fill.child(shimmer);
    }

    track.child(fill).into_any_element()
}
