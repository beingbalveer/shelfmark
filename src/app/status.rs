use super::*;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable};
use gpui_kit::prelude::FluentBuilder;

const STATUS_HEIGHT: f32 = 28.0;

impl Shelfmark {
    pub(super) fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors;
        let extra = crate::theme::extra(self.dark_mode);
        let doc = self.active_doc();
        let path = doc
            .map(|doc| display_path(&doc.path))
            .unwrap_or_else(|| "No file open".to_string());
        let active_path = doc.map(|doc| doc.path.clone());
        let click_path = active_path.clone();
        let key_path = active_path.clone();
        let reveal_label = active_path
            .as_ref()
            .map(|path| format!("Reveal {} in Finder", path.display()))
            .unwrap_or_else(|| "No file open".to_string());
        let ring = theme.ring;
        let words = doc
            .map(|doc| doc.content.split_whitespace().count())
            .unwrap_or(0);
        let minutes = ((words as f32) / 200.0).ceil() as usize;
        let warning = match doc {
            Some(doc) if doc.missing => Some(("Missing · Locate file", IconName::CircleAlert)),
            Some(doc) if doc.external_change => Some(("Changed on disk", IconName::CircleCheck)),
            _ => None,
        };

        div()
            .id("status-bar")
            .flex()
            .items_center()
            .h(px(STATUS_HEIGHT))
            .w_full()
            .flex_shrink_0()
            .px(px(12.))
            .gap(px(12.))
            .bg(theme.status_bar)
            .border_t_1()
            .border_color(theme.status_bar_border)
            .text_size(px(12.))
            .text_color(extra.on_surface_variant)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .flex_1()
                    .min_w_0()
                    .child({
                        let mut control = div()
                            .id("status-path")
                            .relative()
                            .min_w_0()
                            .overflow_hidden()
                            .truncate()
                            .cursor_pointer()
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(px(12.))
                            .role(Role::Button)
                            .aria_label(reveal_label)
                            .border_1()
                            .border_color(hsla(0., 0., 0., 0.))
                            .rounded(px(3.))
                            .px(px(3.))
                            .focus_visible(move |style| style.border_color(ring))
                            .on_click(cx.listener(move |_, _, _, _| {
                                if let Some(path) = &click_path {
                                    let _ = std::process::Command::new("open")
                                        .arg("-R")
                                        .arg(path)
                                        .spawn();
                                }
                            }));
                        if active_path.is_some() {
                            control = control
                                .track_focus(&self.status_focus)
                                .tab_index(0)
                                .on_key_down(cx.listener(move |_, event: &KeyDownEvent, _, cx| {
                                    if !is_activation_key(event) {
                                        return;
                                    }
                                    if let Some(path) = &key_path {
                                        let _ = std::process::Command::new("open")
                                            .arg("-R")
                                            .arg(path)
                                            .spawn();
                                    }
                                    cx.stop_propagation();
                                }));
                        }
                        control.child(path)
                    })
                    .when_some(warning, |this, (label, icon)| {
                        this.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.))
                                .flex_shrink_0()
                                .text_color(extra.warning)
                                .child(Icon::new(icon).with_size(px(13.)).text_color(extra.warning))
                                .child(label),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .flex_shrink_0()
                    .when(doc.is_some_and(|doc| !doc.missing), |this| {
                        this.child(div().text_size(px(12.)).child(format!(
                            "{} words · {minutes} min read",
                            format_count(words)
                        )))
                        .child(
                            div()
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_size(px(12.))
                                .child("UTF-8"),
                        )
                        .child(div().text_size(px(12.)).child("GFM"))
                    })
                    .when_some(self.status.clone(), |this, status| {
                        this.child(
                            div()
                                .text_color(if self.status_is_error {
                                    extra.error
                                } else {
                                    extra.on_surface_variant
                                })
                                .child(status),
                        )
                    }),
            )
    }
}

fn format_count(value: usize) -> String {
    let digits = value.to_string();
    let mut formatted = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            formatted.push(',');
        }
        formatted.push(digit);
    }
    formatted
}
