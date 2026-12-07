//! Standalone "Add URL" window for entering or pasting an HTTP/HTTPS URL or cURL command.

use chronophoto_ui::components::actions::GridCellButton;
use chronophoto_ui::components::forms::GridInputBox;
use chronophoto_ui::components::layout::{
    BrandPlate, PaneBay, PaneBayTone, PanePlate, PanePlateTone, WindowTitleBar,
};
use chronophoto_ui::components::overlays::GridModalFooter;
use chronophoto_ui::components::shared::{CellBorder, GridTone};
use chronophoto_ui::palette::ThemeBackdrop;
use chronophoto_ui::platform::{
    apply_window_backdrop, observe_window_backdrop_sync, sync_theme_and_backdrops,
};
use chronophoto_ui::theme::ChronoAppExt;
use chronophoto_ui::tokens::TYPE_MICRO;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{Theme, TitleBar};
use gpui_kit::*;

use crate::PosthazeApp;
use crate::assets::BRAND_LOGO_SVG;
use crate::curl_parser::parse_url_or_curl;

const ADD_URL_WINDOW_WIDTH: f32 = 540.0;
const ADD_URL_WINDOW_HEIGHT: f32 = 176.0;
const ADD_URL_WINDOW_MIN_WIDTH: f32 = 420.0;

#[derive(Clone)]
pub(crate) struct AddUrlWindowHandle {
    pub window: AnyWindowHandle,
    pub entity: Entity<AddUrlWindow>,
}

pub(crate) struct AddUrlWindow {
    url_input: Entity<InputState>,
    main_window: AnyWindowHandle,
    main_app: WeakEntity<PosthazeApp>,
    focus_handle: FocusHandle,
    _appearance_subscription: Subscription,
    _input_subscription: Subscription,
}

impl AddUrlWindow {
    pub(crate) fn open(
        ui_theme: String,
        main_window: AnyWindowHandle,
        main_app: WeakEntity<PosthazeApp>,
        cx: &mut App,
    ) -> Option<AddUrlWindowHandle> {
        let bounds = Bounds::centered(
            None,
            size(px(ADD_URL_WINDOW_WIDTH), px(ADD_URL_WINDOW_HEIGHT)),
            cx,
        );
        let active_palette = cx.chrono().palette;
        let fallback_theme = ui_theme;

        let mut options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_background: active_palette.backdrop.to_window_background(),
            focus: true,
            show: true,
            kind: WindowKind::Normal,
            is_resizable: true,
            window_min_size: Some(size(
                px(ADD_URL_WINDOW_MIN_WIDTH),
                px(ADD_URL_WINDOW_HEIGHT),
            )),
            ..WindowTitleBar::window_options()
        };
        if let Some(tb) = options.titlebar.as_mut() {
            tb.title = Some("Add Download URL".into());
        }

        let mut window_entity: Option<Entity<AddUrlWindow>> = None;
        let Ok((handle, _)) = gpui_kit::open_window(options, cx, |window, cx| {
            let entity = cx.new(|cx| Self::new(main_window, main_app, window, cx));
            window_entity = Some(entity.clone());
            window.activate_window();
            cx.new(|cx| gpui_kit::base::Root::new(entity, window, cx))
        }) else {
            return None;
        };

        let backdrop_failed = handle
            .update(cx, |_, window, _| {
                let res = apply_window_backdrop(
                    window,
                    active_palette.backdrop,
                    active_palette.tone,
                );
                window.activate_window();
                res.is_err()
            })
            .unwrap_or(false);
        if backdrop_failed && active_palette.backdrop != ThemeBackdrop::Opaque {
            sync_theme_and_backdrops(&fallback_theme, None, cx);
        }

        window_entity.map(|entity| AddUrlWindowHandle {
            window: handle,
            entity,
        })
    }

    fn new(
        main_window: AnyWindowHandle,
        main_app: WeakEntity<PosthazeApp>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let url_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Paste or enter HTTP/HTTPS URL or cURL...")
        });
        url_input.update(cx, |state, cx| {
            state.focus(window, cx);
        });

        let input_subscription =
            cx.subscribe_in(&url_input, window, |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.submit_and_close(window, cx);
                }
            });

        let main_app_for_sub = main_app.clone();
        let appearance_subscription = observe_window_backdrop_sync(window, move |cx| {
            main_app_for_sub
                .read_with(cx, |app, _| app.active_theme_selection())
                .ok()
        });

        Self {
            url_input,
            main_window,
            main_app,
            focus_handle: cx.focus_handle(),
            _appearance_subscription: appearance_subscription,
            _input_subscription: input_subscription,
        }
    }

    pub(crate) fn focus_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.url_input.update(cx, |state, cx| {
            state.focus(window, cx);
        });
    }

    pub(crate) fn set_url(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.url_input.update(cx, |state, cx| {
            state.set_value(url, window, cx);
            state.focus(window, cx);
        });
        cx.notify();
    }

    fn paste_from_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(item) = cx.read_from_clipboard()
            && let Some(text) = item.text()
        {
            let trimmed = text.trim().to_string();
            if !trimmed.is_empty() {
                self.url_input.update(cx, |state, cx| {
                    state.set_value(trimmed, window, cx);
                    state.focus(window, cx);
                });
                cx.notify();
            }
        }
    }

    fn cancel_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.main_app.update(cx, |app, _| {
            app.clear_add_url_window();
        });
        window.remove_window();
    }

    fn submit_and_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let raw = self.url_input.read(cx).value().to_string();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let parsed = parse_url_or_curl(trimmed);
        let main_window = self.main_window;
        let main_app = self.main_app.clone();
        let _ = self.main_app.update(cx, |app, _| {
            app.clear_add_url_window();
        });
        window.remove_window();
        let _ = cx.update_window(main_window, |_, main_win, cx| {
            let _ = main_app.update(cx, |app, cx| {
                app.begin_probe(parsed.url, parsed.headers, main_win, cx);
            });
        });
    }

    fn render_titlebar(&self, cx: &App) -> impl IntoElement {
        let chrono = cx.chrono();
        let palette = chrono.palette;
        let control_radius = chrono.tokens.radii.control;
        let mono = Theme::global(cx).mono_font_family.clone();

        TitleBar::new()
            .h(px(40.0))
            .pl(px(8.0))
            .pr(px(6.0))
            .bg(palette.chrome_bg.hsla())
            .border_b_0()
            .child(
                div().w_full().h_full().flex().items_center().child(
                    div()
                        .h(px(24.0))
                        .px_2p5()
                        .rounded(control_radius)
                        .border_1()
                        .border_color(palette.chrome_border.hsla())
                        .bg(palette.chrome_elevated.hsla())
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(BrandPlate::new("POSTHAZE").logo_svg(BRAND_LOGO_SVG))
                        .child(
                            div()
                                .font_family(mono)
                                .text_size(TYPE_MICRO)
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(palette.chrome_muted.hsla())
                                .child("ADD URL"),
                        ),
                ),
            )
    }
}

impl Render for AddUrlWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.chrono().palette;
        let chrome_bg = palette.chrome_bg.hsla();
        let chrome_border = palette.chrome_border.hsla();
        let chrome_muted = palette.chrome_muted.hsla();
        let chrome_text = palette.chrome_text.hsla();
        let mono = Theme::global(cx).mono_font_family.clone();
        let has_text = !self.url_input.read(cx).value().trim().is_empty();

        let plate_tone = if palette.backdrop == ThemeBackdrop::Mica {
            PanePlateTone::ChromeElevated
        } else {
            PanePlateTone::Surface
        };

        let e_paste = cx.entity().clone();
        let e_cancel = cx.entity().clone();
        let e_submit = cx.entity().clone();

        div()
            .flex()
            .flex_col()
            .size_full()
            .text_color(chrome_text)
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|win, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                if key == "escape" {
                    win.cancel_and_close(window, cx);
                } else if key == "enter" {
                    win.submit_and_close(window, cx);
                }
            }))
            .child(self.render_titlebar(cx))
            .child(
                PaneBay::new("add-url-bay")
                    .axis(Axis::Vertical)
                    .tone(PaneBayTone::Chrome)
                    .gutter(px(0.0))
                    .px(px(8.0))
                    .pt(px(0.0))
                    .pb(px(8.0))
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        PanePlate::new("add-url-plate")
                            .tone(plate_tone)
                            .flex_1()
                            .px_4()
                            .py_3()
                            .justify_center()
                            .gap_2()
                            .child(
                                div()
                                    .font_family(mono)
                                    .text_size(TYPE_MICRO)
                                    .text_color(chrome_muted)
                                    .child("HTTP / HTTPS URL OR CURL COMMAND"),
                            )
                            .child(
                                div()
                                    .h(px(34.0))
                                    .w_full()
                                    .border_1()
                                    .border_color(chrome_border)
                                    .flex()
                                    .items_center()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .h_full()
                                            .px_2p5()
                                            .flex()
                                            .items_center()
                                            .child(GridInputBox::new(&self.url_input).framed(false)),
                                    )
                                    .child(
                                        GridCellButton::new("add-url-paste")
                                            .icon(IconName::ClipboardPaste)
                                            .tooltip("Paste from clipboard")
                                            .tone(GridTone::Chrome)
                                            .border(CellBorder::Start)
                                            .compact(true)
                                            .on_click(move |_, window, cx| {
                                                e_paste.update(cx, |win, cx| {
                                                    win.paste_from_clipboard(window, cx);
                                                });
                                            }),
                                    ),
                            ),
                    ),
            )
            .child(
                div().bg(chrome_bg).child(
                    GridModalFooter::new()
                        .tone(GridTone::Chrome)
                        .child(
                            GridCellButton::new("add-url-cancel")
                                .icon(IconName::X)
                                .label("Cancel")
                                .tone(GridTone::Chrome)
                                .border(CellBorder::Start)
                                .on_click(move |_, window, cx| {
                                    e_cancel.update(cx, |win, cx| {
                                        win.cancel_and_close(window, cx);
                                    });
                                }),
                        )
                        .child(
                            GridCellButton::new("add-url-submit")
                                .icon(IconName::Plus)
                                .label("Probe & Add")
                                .disabled(!has_text)
                                .tone(GridTone::Chrome)
                                .border(CellBorder::Start)
                                .on_click(move |_, window, cx| {
                                    e_submit.update(cx, |win, cx| {
                                        win.submit_and_close(window, cx);
                                    });
                                }),
                        ),
                ),
            )
    }
}
