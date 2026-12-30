use crate::theme_glass;
use crate::tray_win;
use app_service::{AppController, AppSnapshot};
use core_model::{DownloadRequest, GlassMaterial, format_speed};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;

pub struct MiniWidgetView {
    controller: Arc<AppController>,
    snapshot: AppSnapshot,
    brand_icon: Arc<Image>,
}

impl MiniWidgetView {
    pub fn new(controller: Arc<AppController>, cx: &mut Context<Self>) -> Self {
        let snapshot = controller.snapshot();
        let brand_icon = Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../assets/icon-128.png").to_vec(),
        ));
        let ctrl = controller.clone();
        cx.spawn(async move |this, cx| {
            let mut last_ver = 0u64;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(500))
                    .await;
                let ver = ctrl.snapshot_version();
                if ver != last_ver {
                    last_ver = ver;
                    let ok = this.update(cx, |v, cx| {
                        v.snapshot = ctrl.snapshot();
                        cx.notify();
                    });
                    if ok.is_err() {
                        break;
                    }
                }
            }
        })
        .detach();

        Self {
            controller,
            snapshot,
            brand_icon,
        }
    }
}

impl Render for MiniWidgetView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dark = self.snapshot.config.dark_mode;
        let mat = GlassMaterial::LiquidGlass;
        let tokens = theme_glass::tokens(dark, mat);
        let speed = self.snapshot.total_speed_bps();
        let running = self.snapshot.running_count();
        let queued = self.snapshot.queued_count();

        h_flex()
            .id("mini-widget-root")
            .size_full()
            .px_3()
            .py_2()
            .gap_2p5()
            .items_center()
            .justify_between()
            .rounded_2xl()
            .border_1()
            .border_color(tokens.border_active)
            .bg(tokens.sidebar_bg)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                let cfg = this.controller.config();
                for path in paths.paths() {
                    let s = path.to_string_lossy().into_owned();
                    if core_model::is_torrent_target(&s) || core_model::is_metalink_target(&s) {
                        let req = DownloadRequest::new(s, cfg.default_save_dir.clone());
                        let _ = this.controller.submit_task(req);
                    }
                }
                this.snapshot = this.controller.snapshot();
                cx.notify();
            }))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, |_, _, _| {
                        tray_win::restore_main_window();
                    })
                    .child(
                        img(self.brand_icon.clone())
                            .w(px(28.))
                            .h(px(28.))
                            .rounded_lg()
                            .flex_shrink_0(),
                    )
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(tokens.accent_start)
                                    .child(format_speed(speed)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(format!("进行 {running} · 排队 {queued}")),
                            ),
                    ),
            )
            .child(theme_glass::render_speed_sparkline(
                &self.snapshot.speed_history,
                dark,
                22.0,
            ))
            .child(
                Button::new("mini-close")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .on_click(|_, window, _| {
                        window.remove_window();
                    }),
            )
    }
}
