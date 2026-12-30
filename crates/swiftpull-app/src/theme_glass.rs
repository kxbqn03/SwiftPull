use core_model::{GlassMaterial, TaskStatus};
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

pub fn tokens(dark: bool, material: GlassMaterial) -> GlassTokens {
    let translucent = !matches!(material, GlassMaterial::Opaque);
    if dark {
        let window_bg = if translucent {
            linear_gradient(
                145.0,
                linear_color_stop(col(0x0b1222bd), 0.0),
                linear_color_stop(col(0x060a14ce), 1.0),
            )
        } else {
            linear_gradient(
                145.0,
                linear_color_stop(col(0x0b1222ff), 0.0),
                linear_color_stop(col(0x070b14ff), 1.0),
            )
        };
        let sidebar_bg = linear_gradient(
            180.0,
            linear_color_stop(col(if translucent { 0x18233aa8 } else { 0x121b2eff }), 0.0),
            linear_color_stop(col(if translucent { 0x0d142494 } else { 0x0c1322ff }), 1.0),
        );
        let card_bg = linear_gradient(
            165.0,
            linear_color_stop(col(if translucent { 0x1a27428c } else { 0x151f33ff }), 0.0),
            linear_color_stop(col(if translucent { 0x10182b78 } else { 0x0f1728ff }), 1.0),
        );
        let active_nav_bg = linear_gradient(
            135.0,
            linear_color_stop(col(0x38bdf836), 0.0),
            linear_color_stop(col(0x6366f12e), 1.0),
        );
        let inset_rim = BoxShadow {
            color: col(0xffffff38),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.5),
            spread_radius: px(0.),
            inset: true,
        };
        let inset_bottom = BoxShadow {
            color: col(0x38bdf814),
            offset: point(px(0.), px(-1.)),
            blur_radius: px(2.),
            spread_radius: px(0.),
            inset: true,
        };
        let drop_soft = BoxShadow {
            color: col(0x00000059),
            offset: point(px(0.), px(10.)),
            blur_radius: px(28.),
            spread_radius: px(-8.),
            inset: false,
        };
        let drop_deep = BoxShadow {
            color: col(0x00000073),
            offset: point(px(0.), px(16.)),
            blur_radius: px(40.),
            spread_radius: px(-10.),
            inset: false,
        };
        let glow_shadow = vec![
            BoxShadow {
                color: col(0xffffff4a),
                offset: point(px(0.), px(1.)),
                blur_radius: px(1.),
                spread_radius: px(0.),
                inset: true,
            },
            BoxShadow {
                color: col(0x38bdf866),
                offset: point(px(0.), px(4.)),
                blur_radius: px(18.),
                spread_radius: px(-2.),
                inset: false,
            },
        ];

        GlassTokens {
            window_bg,
            sidebar_bg,
            card_bg,
            card_hover_bg: col(if translucent { 0x223354a6 } else { 0x1b2842ff }),
            well_bg: col(if translucent { 0x09101f66 } else { 0x0a101dff }),
            pill_bar_bg: col(if translucent { 0x101a2e78 } else { 0x0d1526ff }),
            border: col(0xffffff24),
            border_strong: col(0x7dd3fc58),
            border_active: col(0x38bdf878),
            accent_start: col(0x38bdf8ff),
            accent_end: col(0x6366f1ff),
            active_nav_bg,
            card_shadows: vec![inset_rim.clone(), inset_bottom, drop_soft],
            floating_shadows: vec![inset_rim, drop_deep],
            glow_shadow,
        }
    } else {
        let window_bg = if translucent {
            linear_gradient(
                145.0,
                linear_color_stop(col(0xf2f6fcb8), 0.0),
                linear_color_stop(col(0xe2ecf8c8), 1.0),
            )
        } else {
            linear_gradient(
                145.0,
                linear_color_stop(col(0xf4f7fbff), 0.0),
                linear_color_stop(col(0xe8eff8ff), 1.0),
            )
        };
        let sidebar_bg = linear_gradient(
            180.0,
            linear_color_stop(col(if translucent { 0xffffffb8 } else { 0xffffffff }), 0.0),
            linear_color_stop(col(if translucent { 0xedf4fc9c } else { 0xf3f7fcff }), 1.0),
        );
        let card_bg = linear_gradient(
            165.0,
            linear_color_stop(col(if translucent { 0xffffffa8 } else { 0xffffffff }), 0.0),
            linear_color_stop(col(if translucent { 0xf4f8fd8e } else { 0xf7fafeff }), 1.0),
        );
        let active_nav_bg = linear_gradient(
            135.0,
            linear_color_stop(col(0x0ea5e928), 0.0),
            linear_color_stop(col(0x4f46e522), 1.0),
        );
        let inset_rim = BoxShadow {
            color: col(0xfffffff0),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.5),
            spread_radius: px(0.),
            inset: true,
        };
        let drop_soft = BoxShadow {
            color: col(0x0f172a18),
            offset: point(px(0.), px(10.)),
            blur_radius: px(28.),
            spread_radius: px(-8.),
            inset: false,
        };
        let drop_deep = BoxShadow {
            color: col(0x0f172a24),
            offset: point(px(0.), px(16.)),
            blur_radius: px(38.),
            spread_radius: px(-10.),
            inset: false,
        };
        let glow_shadow = vec![
            BoxShadow {
                color: col(0xffffff88),
                offset: point(px(0.), px(1.)),
                blur_radius: px(1.),
                spread_radius: px(0.),
                inset: true,
            },
            BoxShadow {
                color: col(0x0ea5e94d),
                offset: point(px(0.), px(4.)),
                blur_radius: px(16.),
                spread_radius: px(-2.),
                inset: false,
            },
        ];

        GlassTokens {
            window_bg,
            sidebar_bg,
            card_bg,
            card_hover_bg: col(if translucent { 0xffffffcc } else { 0xf0f6fdff }),
            well_bg: col(if translucent { 0xdbe5f466 } else { 0xeaf0f8ff }),
            pill_bar_bg: col(if translucent { 0xffffff85 } else { 0xeef3f9ff }),
            border: col(0xffffffcc),
            border_strong: col(0x0284c74d),
            border_active: col(0x0ea5e970),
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

pub fn glass_task_card(dark: bool, material: GlassMaterial, active: bool) -> Div {
    let t = tokens(dark, material);
    v_flex()
        .w_full()
        .p_4()
        .gap_2p5()
        .rounded_2xl()
        .border_1()
        .border_color(if active { t.border_active } else { t.border })
        .bg(t.card_bg)
        .shadow(t.card_shadows)
        .hover(move |s| s.border_color(t.border_strong).bg(t.card_hover_bg))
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
            color: col(if dark { 0xffffff22 } else { 0xffffffcc }),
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
        .gap_1()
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
            color: col(if dark { 0xffffff24 } else { 0xffffffdd }),
            offset: point(px(0.), px(1.)),
            blur_radius: px(1.),
            spread_radius: px(0.),
            inset: true,
        }])
}

pub fn render_ambient_orbs(dark: bool, material: GlassMaterial) -> AnyElement {
    let alpha_scale = match (dark, material) {
        (true, GlassMaterial::Opaque) => 0.45f32,
        (true, _) => 1.0,
        (false, GlassMaterial::Opaque) => 0.40,
        (false, _) => 1.0,
    };
    let orb1_color = col(if dark { 0x38bdf826 } else { 0x38bdf822 });
    let orb2_color = col(if dark { 0x6366f12a } else { 0x6366f11f });
    let orb3_color = col(if dark { 0x2dd4bf1e } else { 0x2dd4bf1e });

    div()
        .absolute()
        .inset_0()
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .w(px(280.))
                .h(px(280.))
                .rounded_full()
                .bg(rgba(0x00000001))
                .shadow(vec![BoxShadow {
                    color: orb1_color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(160.),
                    spread_radius: px(80.),
                    inset: false,
                }])
                .with_animation(
                    "ambient-orb-1",
                    Animation::new(Duration::from_secs(9))
                        .repeat_synced()
                        .with_easing(pulsating_between(0.0, 1.0))
                        .with_max_fps(20.0),
                    move |el, p| {
                        el.left(px(-60.0 + p * 68.0))
                            .top(px(-40.0 + p * 44.0))
                            .opacity((0.65 + 0.35 * p) * alpha_scale)
                    },
                ),
        )
        .child(
            div()
                .absolute()
                .w(px(260.))
                .h(px(260.))
                .rounded_full()
                .bg(rgba(0x00000001))
                .shadow(vec![BoxShadow {
                    color: orb2_color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(160.),
                    spread_radius: px(80.),
                    inset: false,
                }])
                .with_animation(
                    "ambient-orb-2",
                    Animation::new(Duration::from_secs(11))
                        .repeat_synced()
                        .with_easing(pulsating_between(0.0, 1.0))
                        .with_max_fps(20.0),
                    move |el, p| {
                        el.right(px(-40.0 + (1.0 - p) * 60.0))
                            .bottom(px(-60.0 + p * 52.0))
                            .opacity((0.60 + 0.40 * (1.0 - p)) * alpha_scale)
                    },
                ),
        )
        .child(
            div()
                .absolute()
                .w(px(220.))
                .h(px(220.))
                .rounded_full()
                .bg(rgba(0x00000001))
                .shadow(vec![BoxShadow {
                    color: orb3_color,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(150.),
                    spread_radius: px(70.),
                    inset: false,
                }])
                .with_animation(
                    "ambient-orb-3",
                    Animation::new(Duration::from_secs(13))
                        .repeat_synced()
                        .with_easing(pulsating_between(0.0, 1.0))
                        .with_max_fps(20.0),
                    move |el, p| {
                        el.left(px(420.0 + (0.5 - p) * 90.0))
                            .top(px(180.0 + p * 56.0))
                            .opacity((0.50 + 0.40 * p) * alpha_scale)
                    },
                ),
        )
        .into_any_element()
}

pub fn render_pulse_dot(id: impl Into<ElementId>, color: Hsla, active: bool) -> AnyElement {
    let halo = BoxShadow {
        color: color.opacity(0.65),
        offset: point(px(0.), px(0.)),
        blur_radius: px(8.),
        spread_radius: px(1.),
        inset: false,
    };
    let dot = div()
        .w(px(8.))
        .h(px(8.))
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
        dot.opacity(0.75).into_any_element()
    }
}

pub fn render_liquid_progress(
    id_prefix: &str,
    pct: f32,
    status: TaskStatus,
    dark: bool,
) -> AnyElement {
    let ratio = (pct / 100.0).clamp(0.0, 1.0);
    let track_bg = col(if dark { 0x070d1c88 } else { 0xcbd5e178 });
    let track_border = col(if dark { 0xffffff1c } else { 0xffffffcc });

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

    let inner_rim = BoxShadow {
        color: col(0xffffff55),
        offset: point(px(0.), px(1.)),
        blur_radius: px(1.),
        spread_radius: px(0.),
        inset: true,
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

    if status == TaskStatus::Downloading && pct > 1.0 {
        let shimmer_id = SharedString::from(format!("shimmer-{id_prefix}"));
        let shimmer = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(px(72.))
            .bg(linear_gradient(
                90.0,
                linear_color_stop(col(0xffffff00), 0.0),
                linear_color_stop(col(0xffffff58), 1.0),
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

    div()
        .relative()
        .w_full()
        .h(px(10.))
        .rounded_full()
        .overflow_hidden()
        .border_1()
        .border_color(track_border)
        .bg(track_bg)
        .shadow(vec![BoxShadow {
            color: col(if dark { 0x00000066 } else { 0x0f172a18 }),
            offset: point(px(0.), px(1.)),
            blur_radius: px(3.),
            spread_radius: px(0.),
            inset: true,
        }])
        .child(fill)
        .into_any_element()
}
