//! The Shelfmark V2 icon, embedded at compile time.
//!
//! `resources/AppIcon.svg` is the canonical V2 artwork; `tools/render-icon.sh`
//! derives the PNGs below. Nothing touches the filesystem at runtime.
//!
//! There is one cached render for both light and dark surfaces: the terracotta
//! V2 tile carries its own contrast. The empty state and app icon use the full
//! tile. The 15-17 px sidebar and Settings slots crop the same cached render to
//! the V2 document/M so the mark stays legible at that size.

use std::sync::{Arc, OnceLock};

use gpui_kit::*;

const ICON_BYTES: &[u8] = include_bytes!("../resources/AppIcon-512.png");

/// 1024 / 540: the square crop of the V2 document/M used by the tiny slots.
const SMALL_CROP_ZOOM: f32 = 1024.0 / 540.0;

static ICON_RENDER: OnceLock<Option<Arc<RenderImage>>> = OnceLock::new();

fn decode(cx: &mut App, bytes: &'static [u8]) -> Option<Arc<RenderImage>> {
    Image::from_bytes(ImageFormat::Png, bytes.to_vec())
        .to_image_data(cx.svg_renderer())
        .ok()
}

/// Decode the embedded PNG once, synchronously, so the logo is part of the
/// very first painted frame instead of waiting for the async asset loader.
/// Call from the view constructor, where an `App` can supply the SVG renderer
/// required by the image decoder.
pub fn init(cx: &mut App) {
    ICON_RENDER.get_or_init(|| decode(cx, ICON_BYTES));
}

fn image_source() -> ImageSource {
    static ICON_FALLBACK: OnceLock<Arc<Image>> = OnceLock::new();
    match ICON_RENDER.get() {
        Some(Some(image)) => ImageSource::Render(image.clone()),
        _ => ImageSource::Image(
            ICON_FALLBACK
                .get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, ICON_BYTES.to_vec())))
                .clone(),
        ),
    }
}

/// A square Shelfmark logo sized in logical pixels. Sizes below 20 px crop the
/// cached V2 tile to the document/M; larger sizes show the full terracotta tile.
pub fn logo_img(size: f32) -> impl IntoElement {
    let source = image_source();
    if size < 20.0 {
        let zoomed = size * SMALL_CROP_ZOOM;
        let offset = (size - zoomed) / 2.0;
        div()
            .w(px(size))
            .h(px(size))
            .flex_shrink_0()
            .overflow_hidden()
            .child(
                img(source)
                    .w(px(zoomed))
                    .h(px(zoomed))
                    .ml(px(offset))
                    .mt(px(offset))
                    .flex_shrink_0(),
            )
    } else {
        div()
            .w(px(size))
            .h(px(size))
            .flex_shrink_0()
            .child(img(source).size_full())
    }
}
