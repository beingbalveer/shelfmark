use super::{Shelfmark, icon_button, is_activation_key};
use crate::store::ThemePreference;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, IconName, Sizable, StyledExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::rc::Rc;

type ChoiceHandler = Rc<dyn Fn(&mut Shelfmark, &mut Window, &mut Context<Shelfmark>)>;

impl Shelfmark {
    fn settings_focus_handle(&self, id: &'static str, cx: &Context<Self>) -> FocusHandle {
        self.settings_choice_focus
            .borrow_mut()
            .entry(id)
            .or_insert_with(|| cx.focus_handle())
            .clone()
    }

    pub(super) fn set_theme_preference(
        &mut self,
        preference: ThemePreference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let dark = match preference {
            ThemePreference::System => {
                // `window.appearance()` reflects the app-level override installed by
                // `theme::apply`, so clear it briefly to read the actual OS appearance.
                cx.set_window_appearance(None);
                matches!(
                    cx.window_appearance(),
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                )
            }
            ThemePreference::Light => false,
            ThemePreference::Dark => true,
        };
        self.dark_mode = dark;
        self.store.settings.theme = preference;
        self.persist_settings(cx);
        crate::theme::apply(cx, dark, self.font_size, self.ui_scale);
        window.refresh();
        cx.notify();
    }

    pub(super) fn set_font_size(
        &mut self,
        font_size: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.font_size = crate::store::clamp_font_size(font_size);
        self.store.settings.font_size = self.font_size;
        self.persist_settings(cx);
        crate::theme::apply(cx, self.dark_mode, self.font_size, self.ui_scale);
        window.refresh();
        cx.notify();
    }

    /// Step the reading size by one pixel, staying inside 13–20. At a bound the
    /// size is unchanged and the status bar explains why.
    pub(super) fn step_font_size(
        &mut self,
        delta: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = crate::store::clamp_font_size(self.font_size + delta);
        if (next - self.font_size).abs() < f32::EPSILON {
            let bound = if delta > 0.0 { "maximum" } else { "minimum" };
            self.set_status(
                format!("Reading size {:.0} px ({bound})", self.font_size),
                cx,
            );
            cx.notify();
        } else {
            self.set_font_size(next, window, cx);
        }
    }

    pub(super) fn set_ui_scale(&mut self, scale: f32, window: &mut Window, cx: &mut Context<Self>) {
        let scale = crate::store::clamp_ui_scale(scale);
        if (scale - self.ui_scale).abs() < f32::EPSILON {
            return;
        }
        self.ui_scale = scale;
        self.store.settings.ui_scale = scale;
        self.persist_settings(cx);
        crate::theme::apply(cx, self.dark_mode, self.font_size, scale);
        window.refresh();
        cx.notify();
    }

    pub(super) fn restore_settings_defaults(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dark_mode = false;
        self.font_size = crate::store::FONT_SIZE_DEFAULT;
        self.ui_scale = crate::store::UI_SCALE_DEFAULT;
        self.store.settings.theme = ThemePreference::Light;
        self.store.settings.font_size = self.font_size;
        self.store.settings.ui_scale = self.ui_scale;
        self.persist_settings(cx);
        crate::theme::apply(cx, false, self.font_size, self.ui_scale);
        window.refresh();
        cx.notify();
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_settings = false;
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(super) fn render_settings_dialog(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        let extra = crate::theme::extra(self.dark_mode);
        let active_theme = self.store.settings.theme;
        let font_size = self.font_size;
        let ui_scale = self.ui_scale;

        let choice =
            |label: &'static str, active: bool, id: &'static str, on_click: ChoiceHandler| {
                let focus = self.settings_focus_handle(id, cx);
                let ring = if active {
                    theme.primary_foreground
                } else {
                    theme.ring
                };
                let click = Rc::clone(&on_click);
                let keyed = on_click;
                div()
                    .id(id)
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .px(px(8.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .text_size(crate::theme::chrome_text(12.))
                    .font_medium()
                    .text_color(if active {
                        theme.primary_foreground
                    } else {
                        extra.on_surface_variant
                    })
                    .track_focus(&focus)
                    .tab_index(0)
                    .role(Role::RadioButton)
                    .aria_label(label)
                    .aria_toggled(if active {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .border_1()
                    .border_color(hsla(0., 0., 0., 0.))
                    .focus_visible(move |style| style.border_color(ring))
                    .when(active, |this| this.bg(theme.primary))
                    .when(!active, |this| {
                        this.hover(|style| style.bg(theme.list_hover).text_color(theme.foreground))
                    })
                    .on_click(cx.listener(move |this, _, window, cx| click(this, window, cx)))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        if is_activation_key(event) {
                            keyed(this, window, cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(label)
            };

        let step =
            |label: &'static str, id: &'static str, enabled: bool, on_click: ChoiceHandler| {
                div()
                    .id(id)
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(crate::theme::chrome_metric(24.))
                    .h_full()
                    .rounded(px(4.))
                    .text_size(crate::theme::chrome_text(13.))
                    .font_medium()
                    .text_color(if enabled {
                        extra.on_surface_variant
                    } else {
                        extra.on_surface_variant.opacity(0.35)
                    })
                    .when(enabled, |this| {
                        this.cursor_pointer()
                            .hover(|style| style.bg(theme.list_hover).text_color(theme.foreground))
                            .on_click(
                                cx.listener(move |this, _, window, cx| on_click(this, window, cx)),
                            )
                    })
                    .child(label)
            };

        let group = |width: f32, id: &'static str| {
            div()
                .id(id)
                .role(Role::RadioGroup)
                .w(px(width))
                .h(crate::theme::chrome_metric(26.))
                .flex_shrink_0()
                .flex()
                .items_center()
                .p(px(1.))
                .rounded(px(6.))
                .border_1()
                .border_color(extra.outline_variant)
                .bg(extra.surface_container)
        };

        let theme_choices = group(186., "settings-theme-group")
            .child(choice(
                "System",
                active_theme == ThemePreference::System,
                "settings-theme-system",
                Rc::new(|this, window, cx| {
                    this.set_theme_preference(ThemePreference::System, window, cx)
                }),
            ))
            .child(choice(
                "Light",
                active_theme == ThemePreference::Light,
                "settings-theme-light",
                Rc::new(|this, window, cx| {
                    this.set_theme_preference(ThemePreference::Light, window, cx)
                }),
            ))
            .child(choice(
                "Dark",
                active_theme == ThemePreference::Dark,
                "settings-theme-dark",
                Rc::new(|this, window, cx| {
                    this.set_theme_preference(ThemePreference::Dark, window, cx)
                }),
            ));

        let size_stepper = div()
            .w(crate::theme::chrome_metric(150.))
            .h(crate::theme::chrome_metric(26.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .p(px(1.))
            .rounded(px(6.))
            .border_1()
            .border_color(extra.outline_variant)
            .bg(extra.surface_container)
            .child(step(
                "−",
                "settings-size-decrease",
                font_size > crate::store::FONT_SIZE_MIN,
                Rc::new(|this, window, cx| this.step_font_size(-1.0, window, cx)),
            ))
            .child(
                div()
                    .flex_1()
                    .text_center()
                    .text_size(crate::theme::chrome_text(12.5))
                    .font_medium()
                    .text_color(theme.foreground)
                    .child(format!("{} px", font_size.round() as i32)),
            )
            .child(step(
                "+",
                "settings-size-increase",
                font_size < crate::store::FONT_SIZE_MAX,
                Rc::new(|this, window, cx| this.step_font_size(1.0, window, cx)),
            ));

        let preset = |label: &'static str, value: f32, id: &'static str| {
            let active = (font_size - value).abs() < 0.01;
            div()
                .id(id)
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .cursor_pointer()
                .text_size(crate::theme::chrome_text(11.5))
                .font_medium()
                .text_color(if active {
                    theme.primary_foreground
                } else {
                    extra.on_surface_variant
                })
                .when(active, |this| this.bg(theme.primary))
                .when(!active, |this| {
                    this.hover(|style| style.bg(theme.list_hover).text_color(theme.foreground))
                })
                .on_click(
                    cx.listener(move |this, _, window, cx| this.set_font_size(value, window, cx)),
                )
                .child(label)
        };

        let size_presets = group(150., "settings-size-presets")
            .h(crate::theme::chrome_metric(22.))
            .child(preset("14", 14.0, "settings-size-compact"))
            .child(preset("16", 16.0, "settings-size-default"))
            .child(preset("18", 18.0, "settings-size-large"));

        let size_controls = div()
            .flex()
            .flex_col()
            .items_end()
            .gap(px(5.))
            .child(size_stepper)
            .child(size_presets);

        let interface_choices = group(186., "settings-interface-group")
            .child(choice(
                "Small",
                (ui_scale - crate::store::UI_SCALE_SMALL).abs() < 0.01,
                "settings-ui-small",
                Rc::new(|this, window, cx| {
                    this.set_ui_scale(crate::store::UI_SCALE_SMALL, window, cx)
                }),
            ))
            .child(choice(
                "Default",
                (ui_scale - crate::store::UI_SCALE_DEFAULT).abs() < 0.01,
                "settings-ui-default",
                Rc::new(|this, window, cx| {
                    this.set_ui_scale(crate::store::UI_SCALE_DEFAULT, window, cx)
                }),
            ))
            .child(choice(
                "Large",
                (ui_scale - crate::store::UI_SCALE_LARGE).abs() < 0.01,
                "settings-ui-large",
                Rc::new(|this, window, cx| {
                    this.set_ui_scale(crate::store::UI_SCALE_LARGE, window, cx)
                }),
            ));

        let interface_percent = (ui_scale * 100.0).round() as i32;

        let hairline = extra.outline_variant.opacity(0.7);

        let section_label = |label: &'static str| {
            div()
                .text_size(crate::theme::chrome_text(11.))
                .font_semibold()
                .text_color(extra.on_surface_variant)
                .child(label)
        };

        let restore_focus = self.settings_focus_handle("settings-restore", cx);
        let restore_ring = theme.ring;

        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.overlay)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.close_settings(window, cx);
                }),
            )
            .child(
                div()
                    .w(px(580.))
                    .flex()
                    .flex_col()
                    .rounded(px(6.))
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        // Header strip mirrors the app header: 38px, warm surface,
                        // hairline bottom border, compact title and close control.
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .h(crate::theme::chrome_metric(38.))
                            .px(px(16.))
                            .bg(extra.surface_low)
                            .border_b_1()
                            .border_color(hairline)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(crate::logo::logo_img(17.))
                                    .child(
                                        div()
                                            .text_size(crate::theme::chrome_text(13.))
                                            .font_semibold()
                                            .text_color(theme.foreground)
                                            .child("Settings"),
                                    ),
                            )
                            .child(
                                icon_button(
                                    cx,
                                    "settings-close",
                                    IconName::Close,
                                    "Close (Esc)",
                                    14.,
                                    26.,
                                    (extra.toolbar_icon, extra.toolbar_icon_hover),
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.close_settings(window, cx);
                                })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .px(px(22.))
                            .child(
                                div()
                                    .pt(px(16.))
                                    .pb(px(6.))
                                    .child(section_label("APPEARANCE")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(24.))
                                    .pb(px(12.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.))
                                            .child(
                                                div()
                                                    .text_size(crate::theme::chrome_text(13.))
                                                    .font_medium()
                                                    .text_color(theme.foreground)
                                                    .child("Theme"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(crate::theme::chrome_text(11.5))
                                                    .text_color(extra.on_surface_variant)
                                                    .child(
                                                        "Follow macOS or lock a fixed appearance.",
                                                    ),
                                            ),
                                    )
                                    .child(theme_choices),
                            )
                            .child(div().h(px(1.)).w_full().bg(hairline))
                            .child(
                                div()
                                    .pt(px(14.))
                                    .pb(px(6.))
                                    .child(section_label("TEXT SIZE")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(24.))
                                    .pb(px(12.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.))
                                            .child(
                                                div()
                                                    .text_size(crate::theme::chrome_text(13.))
                                                    .font_medium()
                                                    .text_color(theme.foreground)
                                                    .child("Reading size"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(crate::theme::chrome_text(11.5))
                                                    .text_color(extra.on_surface_variant)
                                                    .child("Base size for editor and preview text."),
                                            ),
                                    )
                                    .child(size_controls),
                            )
                            .child(div().h(px(1.)).w_full().bg(hairline))
                            .child(
                                div()
                                    .pt(px(14.))
                                    .pb(px(6.))
                                    .child(section_label("INTERFACE")),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(24.))
                                    .pb(px(12.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.))
                                            .child(
                                                div()
                                                    .text_size(crate::theme::chrome_text(13.))
                                                    .font_medium()
                                                    .text_color(theme.foreground)
                                                    .child("Interface size"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(crate::theme::chrome_text(11.5))
                                                    .text_color(extra.on_surface_variant)
                                                    .child(format!(
                                                        "Scales sidebar, status bar, and labels · {interface_percent}%"
                                                    )),
                                            ),
                                    )
                                    .child(interface_choices),
                            )
                            .child(div().h(px(1.)).w_full().bg(hairline))
                            .child(
                                // Live sample at the selected reading size.
                                div()
                                    .pt(px(12.))
                                    .pb(px(16.))
                                    .child(
                                        div()
                                            .w_full()
                                            .px(px(14.))
                                            .py(px(12.))
                                            .rounded(px(6.))
                                            .border_1()
                                            .border_color(extra.outline_variant.opacity(0.55))
                                            .bg(extra.surface_container)
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .pb(px(6.))
                                                    .child(
                                                        div()
                                                            .text_size(crate::theme::chrome_text(10.5))
                                                            .font_semibold()
                                                            .text_color(extra.on_surface_variant)
                                                            .child("PREVIEW"),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(crate::theme::chrome_text(10.5))
                                                            .text_color(extra.on_surface_variant)
                                                            .child(format!("{} PX", font_size)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(font_size))
                                                    .line_height(relative(1.55))
                                                    .text_color(theme.foreground)
                                                    .child(
                                                        "The quick brown fox jumps over the lazy dog. Markdown preview text at your chosen reading size.",
                                                    ),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        // Footer strip: quiet build label plus the primary action.
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .h(crate::theme::chrome_metric(38.))
                            .px(px(16.))
                            .bg(extra.surface_low)
                            .border_t_1()
                            .border_color(hairline)
                            .child(
                                div()
                                    .text_size(crate::theme::chrome_text(11.))
                                    .text_color(extra.on_surface_variant)
                                    .child(format!(
                                        "Shelfmark {} · Rust + GPUI",
                                        env!("CARGO_PKG_VERSION")
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.))
                                    .child(
                                        div()
                                            .id("settings-restore")
                                            .cursor_pointer()
                                            .text_size(crate::theme::chrome_text(11.5))
                                            .text_color(extra.on_surface_variant)
                                            .track_focus(&restore_focus)
                                            .tab_index(0)
                                            .role(Role::Button)
                                            .aria_label("Restore Defaults")
                                            .border_1()
                                            .border_color(hsla(0., 0., 0., 0.))
                                            .rounded(px(3.))
                                            .px(px(4.))
                                            .focus_visible(move |style| {
                                                style.border_color(restore_ring)
                                            })
                                            .hover(|style| style.text_color(theme.foreground))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.restore_settings_defaults(window, cx)
                                            }))
                                            .on_key_down(cx.listener(
                                                |this, event: &KeyDownEvent, window, cx| {
                                                    if is_activation_key(event) {
                                                        this.restore_settings_defaults(window, cx);
                                                        cx.stop_propagation();
                                                    }
                                                },
                                            ))
                                            .child("Restore Defaults"),
                                    )
                                    .child(
                                        Button::new("settings-done")
                                            .primary()
                                            .small()
                                            .h(px(26.))
                                            .px(px(14.))
                                            .rounded(px(5.))
                                            .label("Done")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.close_settings(window, cx);
                                            })),
                                    ),
                            ),
                    ),
            )
    }
}
