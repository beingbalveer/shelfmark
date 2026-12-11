use gpui_kit::component::Theme;
use gpui_kit::component::ThemeMode;
use gpui_kit::component::highlighter::HighlightTheme;
use gpui_kit::{App, Hsla, Pixels, WindowAppearance, px, rgb};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

/// The smallest readable chrome text size, applied after scaling.
pub const CHROME_TEXT_MIN: f32 = 12.0;

/// Process-wide interface scale. `theme::apply` is the only writer, so every
/// theme path publishes the same value the UI reads while rendering.
static UI_SCALE: AtomicU32 = AtomicU32::new(1.0f32.to_bits());

pub fn ui_scale() -> f32 {
    f32::from_bits(UI_SCALE.load(Ordering::Relaxed))
}

fn set_ui_scale(scale: f32) {
    UI_SCALE.store(scale.to_bits(), Ordering::Relaxed);
}

/// Chrome text size in px for a base size: scaled by the interface preference
/// and never smaller than [`CHROME_TEXT_MIN`].
pub fn chrome_text_at(base: f32, scale: f32) -> f32 {
    (base * scale).max(CHROME_TEXT_MIN)
}

/// Chrome text size, scaled by the current interface preference.
pub fn chrome_text(base: f32) -> Pixels {
    px(chrome_text_at(base, ui_scale()))
}

/// Chrome layout metric (row height, bar height, spacing) scaled by the
/// current interface preference. Metrics have no readability floor.
pub fn chrome_metric(base: f32) -> Pixels {
    px(base * ui_scale())
}

const WARM_LIGHT_HIGHLIGHT: &str = r##"{
  "name": "Shelfmark Warm Light",
  "appearance": "light",
  "style": {
    "editor.background": "#FFFFFF",
    "editor.foreground": "#1B1C1C",
    "editor.active_line.background": "#F5F3F3",
    "editor.line_number": "#8A8585",
    "editor.active_line_number": "#444748",
    "syntax": {
      "attribute": { "color": "#B45309" },
      "boolean": { "color": "#9A3412" },
      "comment": { "color": "#8A8585", "font_style": "italic" },
      "comment.doc": { "color": "#8A8585", "font_style": "italic" },
      "constant": { "color": "#9A3412" },
      "constructor": { "color": "#7C2D12" },
      "embedded": { "color": "#404040" },
      "emphasis": { "font_style": "italic" },
      "emphasis.strong": { "font_weight": 700 },
      "enum": { "color": "#78350F" },
      "function": { "color": "#7C2D12" },
      "hint": { "color": "#6B6B6B" },
      "keyword": { "color": "#9A3412" },
      "label": { "color": "#57534E" },
      "link_text": { "color": "#B45309" },
      "link_uri": { "color": "#B45309" },
      "number": { "color": "#B45309" },
      "operator": { "color": "#57534E" },
      "predictive": { "color": "#6B6B6B", "font_style": "italic" },
      "preproc": { "color": "#B45309" },
      "primary": { "color": "#1B1C1C" },
      "property": { "color": "#404040" },
      "punctuation": { "color": "#57534E" },
      "punctuation.bracket": { "color": "#747878" },
      "punctuation.delimiter": { "color": "#747878" },
      "punctuation.list_marker": { "color": "#B45309" },
      "punctuation.special": { "color": "#B45309" },
      "string": { "color": "#3F6212" },
      "string.escape": { "color": "#B45309" },
      "string.regex": { "color": "#9A3412" },
      "string.special": { "color": "#3F6212" },
      "string.special.symbol": { "color": "#3F6212" },
      "tag": { "color": "#57534E" },
      "tag.doctype": { "color": "#57534E" },
      "text.code.span": { "color": "#404040" },
      "text.literal": { "color": "#3F6212" },
      "title": { "color": "#1B1C1C" },
      "type": { "color": "#78350F" },
      "variable": { "color": "#1B1C1C" },
      "variable.special": { "color": "#9A3412" },
      "variant": { "color": "#9A3412" }
    }
  }
}"##;

const WARM_DARK_HIGHLIGHT: &str = r##"{
  "name": "Shelfmark Warm Dark",
  "appearance": "dark",
  "style": {
    "editor.background": "#121314",
    "editor.foreground": "#E3E2E2",
    "editor.active_line.background": "#1B1C1C",
    "editor.line_number": "#8E9192",
    "editor.active_line_number": "#C4C7C7",
    "syntax": {
      "attribute": { "color": "#F0B35A" },
      "boolean": { "color": "#F0A868" },
      "comment": { "color": "#8A8A8A", "font_style": "italic" },
      "comment.doc": { "color": "#8A8A8A", "font_style": "italic" },
      "constant": { "color": "#F0A868" },
      "constructor": { "color": "#F5C97A" },
      "embedded": { "color": "#D6D6D6" },
      "emphasis": { "font_style": "italic" },
      "emphasis.strong": { "font_weight": 700 },
      "enum": { "color": "#D7B56D" },
      "function": { "color": "#F5C97A" },
      "hint": { "color": "#A8A8A8" },
      "keyword": { "color": "#F0A868" },
      "label": { "color": "#C4C7C7" },
      "link_text": { "color": "#E8B86D" },
      "link_uri": { "color": "#E8B86D" },
      "number": { "color": "#E8B86D" },
      "operator": { "color": "#C4C7C7" },
      "predictive": { "color": "#A8A8A8", "font_style": "italic" },
      "preproc": { "color": "#F0B35A" },
      "primary": { "color": "#E3E2E2" },
      "property": { "color": "#D6D6D6" },
      "punctuation": { "color": "#C4C7C7" },
      "punctuation.bracket": { "color": "#A8A8A8" },
      "punctuation.delimiter": { "color": "#A8A8A8" },
      "punctuation.list_marker": { "color": "#F0B35A" },
      "punctuation.special": { "color": "#F0B35A" },
      "string": { "color": "#A3B565" },
      "string.escape": { "color": "#F0B35A" },
      "string.regex": { "color": "#F0A868" },
      "string.special": { "color": "#A3B565" },
      "string.special.symbol": { "color": "#A3B565" },
      "tag": { "color": "#C4C7C7" },
      "tag.doctype": { "color": "#C4C7C7" },
      "text.code.span": { "color": "#D6D6D6" },
      "text.literal": { "color": "#C8D7A8" },
      "title": { "color": "#E3E2E2" },
      "type": { "color": "#D7B56D" },
      "variable": { "color": "#E3E2E2" },
      "variable.special": { "color": "#F0A868" },
      "variant": { "color": "#F0A868" }
    }
  }
}"##;

fn warm_highlight_theme(dark: bool) -> Arc<HighlightTheme> {
    static LIGHT: OnceLock<Arc<HighlightTheme>> = OnceLock::new();
    static DARK: OnceLock<Arc<HighlightTheme>> = OnceLock::new();
    if dark {
        DARK.get_or_init(|| {
            Arc::new(serde_json::from_str(WARM_DARK_HIGHLIGHT).expect("valid warm dark theme"))
        })
        .clone()
    } else {
        LIGHT
            .get_or_init(|| {
                Arc::new(
                    serde_json::from_str(WARM_LIGHT_HIGHLIGHT).expect("valid warm light theme"),
                )
            })
            .clone()
    }
}

/// Palette values used by the Stitch design that do not map one-to-one onto the
/// component theme tokens.
#[derive(Clone, Copy)]
pub struct ExtraColors {
    pub surface_low: Hsla,
    pub surface_container: Hsla,
    pub on_surface_variant: Hsla,
    pub outline_variant: Hsla,
    /// Palette green retained for future use; the status bar no longer shows a
    /// linked/success indicator.
    #[allow(dead_code)]
    pub success: Hsla,
    pub success_container: Hsla,
    pub on_success_container: Hsla,
    pub warning: Hsla,
    pub warning_container: Hsla,
    pub on_warning_container: Hsla,
    pub error: Hsla,
    pub code_bg: Hsla,
    pub code_fg: Hsla,
    pub quote_bg: Hsla,
    pub quote_fg: Hsla,
    pub tag_bg: Hsla,
    pub tag_fg: Hsla,
    pub toolbar_icon: Hsla,
    pub toolbar_icon_hover: Hsla,
    pub tab_icon: Hsla,
    pub tab_icon_active: Hsla,
    pub file_tints: [Hsla; 4],
    /// Retained folder tint palette for callers that still want the old
    /// per-folder accent; the sidebar uses one blue-gray folder color now.
    #[allow(dead_code)]
    pub folder_tints: [Hsla; 4],
}

pub fn extra(dark: bool) -> ExtraColors {
    if dark {
        ExtraColors {
            surface_low: rgb(0x1b1c1c).into(),
            surface_container: rgb(0x1f2020).into(),
            on_surface_variant: rgb(0xc4c7c7).into(),
            outline_variant: rgb(0x444748).into(),
            success: rgb(0x6bbf87).into(),
            success_container: rgb(0x1b3a26).into(),
            on_success_container: rgb(0xdcfce7).into(),
            warning: rgb(0xf0b35a).into(),
            warning_container: rgb(0x4a3618).into(),
            on_warning_container: rgb(0xfef3c7).into(),
            error: rgb(0xffb4ab).into(),
            code_bg: rgb(0x292a2a).into(),
            code_fg: rgb(0xd6d6d6).into(),
            quote_bg: rgb(0x242a1c).into(),
            quote_fg: rgb(0xc8d7a8).into(),
            tag_bg: rgb(0x292a2a).into(),
            tag_fg: rgb(0xc4c7c7).into(),
            toolbar_icon: rgb(0x9ca3af).into(),
            toolbar_icon_hover: rgb(0xf3f4f6).into(),
            tab_icon: rgb(0x9ca3af).into(),
            tab_icon_active: rgb(0xe5e7eb).into(),
            file_tints: [
                rgb(0xf59e0b).into(),
                rgb(0xa3b565).into(),
                rgb(0xc8b6a6).into(),
                rgb(0xa8a8a8).into(),
            ],
            folder_tints: [
                rgb(0xf59e0b).into(),
                rgb(0xa3b565).into(),
                rgb(0xc8b6a6).into(),
                rgb(0xa8a8a8).into(),
            ],
        }
    } else {
        ExtraColors {
            surface_low: rgb(0xf5f3f3).into(),
            surface_container: rgb(0xefeded).into(),
            on_surface_variant: rgb(0x444748).into(),
            outline_variant: rgb(0xc4c7c7).into(),
            success: rgb(0x15803d).into(),
            success_container: rgb(0xdcfce7).into(),
            on_success_container: rgb(0x14532d).into(),
            warning: rgb(0xb45309).into(),
            warning_container: rgb(0xfef3c7).into(),
            on_warning_container: rgb(0x78350f).into(),
            error: rgb(0xba1a1a).into(),
            code_bg: rgb(0xf2f0f0).into(),
            code_fg: rgb(0x404040).into(),
            quote_bg: rgb(0xf4f7ed).into(),
            quote_fg: rgb(0x3f6212).into(),
            tag_bg: rgb(0xf5f3f3).into(),
            tag_fg: rgb(0x57534e).into(),
            toolbar_icon: rgb(0x4b5563).into(),
            toolbar_icon_hover: rgb(0x111827).into(),
            tab_icon: rgb(0x6b7280).into(),
            tab_icon_active: rgb(0x374151).into(),
            file_tints: [
                rgb(0xb45309).into(),
                rgb(0x3f6212).into(),
                rgb(0x57534e).into(),
                rgb(0x747878).into(),
            ],
            folder_tints: [
                rgb(0xb45309).into(),
                rgb(0x3f6212).into(),
                rgb(0x57534e).into(),
                rgb(0x747878).into(),
            ],
        }
    }
}

/// Applies the warm-neutral Stitch palette to the light or dark app theme and
/// publishes the interface scale used by the chrome helpers.
pub fn apply(cx: &mut App, dark: bool, font_size: f32, ui_scale: f32) {
    set_ui_scale(crate::store::clamp_ui_scale(ui_scale));

    cx.set_window_appearance(Some(if dark {
        WindowAppearance::Dark
    } else {
        WindowAppearance::Light
    }));

    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );

    Theme::update(cx, |theme| {
        theme.font_family = ".SystemUIFont".into();
        theme.mono_font_family = "Menlo".into();
        theme.font_size = px(font_size);
        theme.mono_font_size = px(13.);
        theme.radius = px(4.);
        theme.radius_lg = px(8.);
        theme.window_radius = px(0.);
        theme.shadow = false;
        theme.focus_ring = false;
        theme.highlight_theme = warm_highlight_theme(dark);

        let c = &mut theme.colors;
        if dark {
            c.background = rgb(0x121314).into();
            c.foreground = rgb(0xe3e2e2).into();
            c.border = rgb(0x444748).into();
            c.window_border = rgb(0x444748).into();

            c.sidebar = rgb(0x1b1c1c).into();
            c.sidebar_foreground = rgb(0xe3e2e2).into();
            c.sidebar_border = rgb(0x444748).into();
            c.sidebar_accent = rgb(0x343535).into();
            c.sidebar_accent_foreground = rgb(0xf2f0f0).into();
            c.sidebar_primary = rgb(0xc8c6c6).into();
            c.sidebar_primary_foreground = rgb(0x303030).into();

            c.title_bar = rgb(0x1f2020).into();
            c.title_bar_border = rgb(0x444748).into();
            c.tab_bar = rgb(0x1f2020).into();
            c.tab_bar_segmented = rgb(0x292a2a).into();
            c.tab = rgb(0x1f2020).into();
            c.tab_active = rgb(0x121314).into();
            c.tab_foreground = rgb(0xc4c7c7).into();
            c.tab_active_foreground = rgb(0xe3e2e2).into();
            c.status_bar = rgb(0x1f2020).into();
            c.status_bar_border = rgb(0x444748).into();

            c.list = rgb(0x1b1c1c).into();
            c.list_even = rgb(0x1b1c1c).into();
            c.list_head = rgb(0x1b1c1c).into();
            c.list_hover = rgb(0x292a2a).into();
            c.list_active = rgb(0x343535).into();
            c.list_active_border = rgb(0xc8c6c6).into();

            c.table = rgb(0x121314).into();
            c.table_even = rgb(0x1b1c1c).into();
            c.table_active = rgb(0x292a2a).into();
            c.table_active_border = rgb(0x444748).into();
            c.table_head = rgb(0x1f2020).into();
            c.table_head_foreground = rgb(0xc4c7c7).into();
            c.table_hover = rgb(0x1f2020).into();
            c.table_row_border = rgb(0x343535).into();
            c.table_foot = rgb(0x1b1c1c).into();
            c.table_foot_foreground = rgb(0xc4c7c7).into();

            c.primary = rgb(0xc8c6c6).into();
            c.primary_foreground = rgb(0x303030).into();
            c.primary_hover = rgb(0xe3e2e2).into();
            c.primary_active = rgb(0xadabab).into();
            c.accent = rgb(0x292a2a).into();
            c.accent_foreground = rgb(0xe3e2e2).into();
            c.secondary = rgb(0x292a2a).into();
            c.secondary_foreground = rgb(0xe3e2e2).into();
            c.secondary_hover = rgb(0x343535).into();
            c.secondary_active = rgb(0x444748).into();
            c.selection = rgb(0x444748).into();
            c.link = rgb(0xe8b86d).into();
            c.link_hover = rgb(0xf3c677).into();
            c.link_active = rgb(0xd19a4a).into();
            c.muted = rgb(0x1f2020).into();
            c.muted_foreground = rgb(0xc4c7c7).into();
            c.popover = rgb(0x1b1c1c).into();
            c.popover_foreground = rgb(0xe3e2e2).into();
            c.input = rgb(0x444748).into();
            c.caret = rgb(0xc8c6c6).into();
            c.ring = rgb(0xc8c6c6).into();
            c.overlay = rgb(0x000000).opacity(0.55).into();

            c.button = rgb(0x292a2a).into();
            c.button_hover = rgb(0x343535).into();
            c.button_active = rgb(0x444748).into();
            c.button_foreground = rgb(0xe3e2e2).into();
            c.button_primary = rgb(0xc8c6c6).into();
            c.button_primary_hover = rgb(0xe3e2e2).into();
            c.button_primary_active = rgb(0xadabab).into();
            c.button_primary_foreground = rgb(0x303030).into();
            c.button_secondary = rgb(0x292a2a).into();
            c.button_secondary_hover = rgb(0x343535).into();
            c.button_secondary_active = rgb(0x444748).into();
            c.button_secondary_foreground = rgb(0xe3e2e2).into();

            c.scrollbar = rgb(0x121314).opacity(0.0).into();
            c.scrollbar_thumb = rgb(0x444748).into();
            c.scrollbar_thumb_hover = rgb(0x5e5e5e).into();

            c.success = rgb(0x6bbf87).into();
            c.success_foreground = rgb(0x121314).into();
            c.warning = rgb(0xf0b35a).into();
            c.warning_foreground = rgb(0x121314).into();
            c.danger = rgb(0xffb4ab).into();
            c.danger_foreground = rgb(0x690005).into();
            c.info = rgb(0xc4c7c7).into();
            c.info_foreground = rgb(0x121314).into();
        } else {
            c.background = rgb(0xfbf9f9).into();
            c.foreground = rgb(0x1b1c1c).into();
            c.border = rgb(0xc4c7c7).into();
            c.window_border = rgb(0xc4c7c7).into();

            c.sidebar = rgb(0xf5f3f3).into();
            c.sidebar_foreground = rgb(0x1b1c1c).into();
            c.sidebar_border = rgb(0xc4c7c7).into();
            c.sidebar_accent = rgb(0xe3e2e2).into();
            c.sidebar_accent_foreground = rgb(0x1b1c1c).into();
            c.sidebar_primary = rgb(0x2a2a2a).into();
            c.sidebar_primary_foreground = rgb(0xffffff).into();

            c.title_bar = rgb(0xefeded).into();
            c.title_bar_border = rgb(0xc4c7c7).into();
            c.tab_bar = rgb(0xefeded).into();
            c.tab_bar_segmented = rgb(0xe9e8e7).into();
            c.tab = rgb(0xefeded).into();
            c.tab_active = rgb(0xffffff).into();
            c.tab_foreground = rgb(0x444748).into();
            c.tab_active_foreground = rgb(0x1b1c1c).into();
            c.status_bar = rgb(0xefeded).into();
            c.status_bar_border = rgb(0xc4c7c7).into();

            c.list = rgb(0xf5f3f3).into();
            c.list_even = rgb(0xf5f3f3).into();
            c.list_head = rgb(0xf5f3f3).into();
            c.list_hover = rgb(0xe9e8e7).into();
            c.list_active = rgb(0xe3e2e2).into();
            c.list_active_border = rgb(0x2a2a2a).into();

            c.table = rgb(0xffffff).into();
            c.table_even = rgb(0xfbf9f9).into();
            c.table_active = rgb(0xf5f3f3).into();
            c.table_active_border = rgb(0xc4c7c7).into();
            c.table_head = rgb(0xefeded).into();
            c.table_head_foreground = rgb(0x444748).into();
            c.table_hover = rgb(0xf5f3f3).into();
            c.table_row_border = rgb(0xdcd9d9).into();
            c.table_foot = rgb(0xf5f3f3).into();
            c.table_foot_foreground = rgb(0x444748).into();

            c.primary = rgb(0x2a2a2a).into();
            c.primary_foreground = rgb(0xffffff).into();
            c.primary_hover = rgb(0x404040).into();
            c.primary_active = rgb(0x1b1c1c).into();
            c.accent = rgb(0xe9e8e7).into();
            c.accent_foreground = rgb(0x1b1c1c).into();
            c.secondary = rgb(0xf5f3f3).into();
            c.secondary_foreground = rgb(0x1b1c1c).into();
            c.secondary_hover = rgb(0xe9e8e7).into();
            c.secondary_active = rgb(0xe3e2e2).into();
            c.selection = rgb(0xe3e2e2).into();
            c.link = rgb(0xb45309).into();
            c.link_hover = rgb(0x92400e).into();
            c.link_active = rgb(0x78350f).into();
            c.muted = rgb(0xf5f3f3).into();
            c.muted_foreground = rgb(0x444748).into();
            c.popover = rgb(0xffffff).into();
            c.popover_foreground = rgb(0x1b1c1c).into();
            c.input = rgb(0xc4c7c7).into();
            c.caret = rgb(0x2a2a2a).into();
            c.ring = rgb(0x2a2a2a).into();
            c.overlay = rgb(0x000000).opacity(0.22).into();

            c.button = rgb(0xf5f3f3).into();
            c.button_hover = rgb(0xe9e8e7).into();
            c.button_active = rgb(0xe3e2e2).into();
            c.button_foreground = rgb(0x1b1c1c).into();
            c.button_primary = rgb(0x2a2a2a).into();
            c.button_primary_hover = rgb(0x404040).into();
            c.button_primary_active = rgb(0x1b1c1c).into();
            c.button_primary_foreground = rgb(0xffffff).into();
            c.button_secondary = rgb(0xffffff).into();
            c.button_secondary_hover = rgb(0xf5f3f3).into();
            c.button_secondary_active = rgb(0xe9e8e7).into();
            c.button_secondary_foreground = rgb(0x1b1c1c).into();

            c.scrollbar = rgb(0xfbf9f9).opacity(0.0).into();
            c.scrollbar_thumb = rgb(0xc4c7c7).into();
            c.scrollbar_thumb_hover = rgb(0xa8a8a8).into();

            c.success = rgb(0x15803d).into();
            c.success_foreground = rgb(0xffffff).into();
            c.warning = rgb(0xb45309).into();
            c.warning_foreground = rgb(0xffffff).into();
            c.danger = rgb(0xba1a1a).into();
            c.danger_foreground = rgb(0xffffff).into();
            c.info = rgb(0x57534e).into();
            c.info_foreground = rgb(0xffffff).into();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chrome_text_scales_with_a_readable_floor() {
        assert_eq!(chrome_text_at(10.5, 0.9), CHROME_TEXT_MIN);
        assert_eq!(chrome_text_at(11.5, 1.0), CHROME_TEXT_MIN);
        assert_eq!(chrome_text_at(12.0, 1.0), 12.0);
        assert!(chrome_text_at(13.0, 1.15) > 13.0);
        assert!((chrome_text_at(13.0, 1.15) - 13.0 * 1.15).abs() < f32::EPSILON);
    }
}
