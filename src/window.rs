//! Window-frame repair for bounds restored from a previous session.
//!
//! A frame saved while a second display was attached is meaningless once that
//! display is gone: AppKit will happily place the window in dead space. The
//! helper here is pure so the placement rules can be unit-tested without a
//! running app; `main` feeds it the primary screen's visible area.

use crate::store::WindowRect;

/// Smallest window the app allows, matching the native window minimum.
pub const MIN_WIDTH: f32 = 900.0;
pub const MIN_HEIGHT: f32 = 600.0;

/// Size used when a stored frame is missing or unusable.
pub const DEFAULT_WIDTH: f32 = 1180.0;
pub const DEFAULT_HEIGHT: f32 = 800.0;

/// How much of a restored frame must remain on a screen for the stored size
/// and position to be kept. Anything less is treated as "display removed" and
/// the window is centered instead.
const MIN_VISIBLE_WIDTH: f32 = 200.0;
const MIN_VISIBLE_HEIGHT: f32 = 150.0;

/// Repair a restored window frame so it lands fully inside one of the currently
/// connected screens.
///
/// `visible_frames` are the screens' usable areas in the same top-left,
/// screen-local coordinate space as the stored rect; the first entry is the
/// primary screen. The window keeps its stored size (within the 900x600
/// minimum and the screen size) and is moved just far enough to fit when it
/// still overlaps a screen by at least 200x150. Without such an overlap - a
/// display was unplugged - the window is centered at the default size.
pub fn clamp_window_rect(rect: WindowRect, visible_frames: &[WindowRect]) -> WindowRect {
    let rect = sanitize(rect);
    let frames: Vec<WindowRect> = visible_frames
        .iter()
        .copied()
        .filter(is_usable_frame)
        .collect();

    let Some(frame) = choose_frame(rect, &frames) else {
        return default_rect();
    };

    let (visible_width, visible_height) = intersection_size(rect, frame);
    if visible_width >= MIN_VISIBLE_WIDTH && visible_height >= MIN_VISIBLE_HEIGHT {
        fit_inside(frame, rect)
    } else {
        centered(frame, DEFAULT_WIDTH, DEFAULT_HEIGHT)
    }
}

fn default_rect() -> WindowRect {
    WindowRect {
        x: 0.0,
        y: 0.0,
        width: DEFAULT_WIDTH,
        height: DEFAULT_HEIGHT,
    }
}

/// Treat non-finite or non-positive values as "not stored" rather than letting
/// them poison the geometry.
fn sanitize(rect: WindowRect) -> WindowRect {
    WindowRect {
        x: finite_or(rect.x, 0.0),
        y: finite_or(rect.y, 0.0),
        width: positive_or(rect.width, DEFAULT_WIDTH),
        height: positive_or(rect.height, DEFAULT_HEIGHT),
    }
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

fn positive_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() && value > 0.0 {
        value
    } else {
        fallback
    }
}

fn is_usable_frame(frame: &WindowRect) -> bool {
    frame.x.is_finite()
        && frame.y.is_finite()
        && frame.width.is_finite()
        && frame.height.is_finite()
        && frame.width > 0.0
        && frame.height > 0.0
}

/// The screen with the largest overlap; the primary screen when the frame
/// touches nothing.
fn choose_frame(rect: WindowRect, frames: &[WindowRect]) -> Option<WindowRect> {
    let mut best: Option<(f32, WindowRect)> = None;
    for frame in frames.iter().copied() {
        let (width, height) = intersection_size(rect, frame);
        let area = width * height;
        if best.is_none_or(|(best_area, _)| area > best_area) {
            best = Some((area, frame));
        }
    }
    best.map(|(_, frame)| frame)
        .or_else(|| frames.first().copied())
}

/// Size of the overlapping rectangle, floored at zero per axis.
fn intersection_size(a: WindowRect, b: WindowRect) -> (f32, f32) {
    let width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    (width.max(0.0), height.max(0.0))
}

/// Keep the stored size within what the screen can show (but never below the
/// window minimum, which wins on a screen too small for it) and slide the
/// origin back inside the frame.
fn fit_inside(frame: WindowRect, rect: WindowRect) -> WindowRect {
    let width = rect.width.clamp(MIN_WIDTH, frame.width.max(MIN_WIDTH));
    let height = rect.height.clamp(MIN_HEIGHT, frame.height.max(MIN_HEIGHT));
    WindowRect {
        x: clamp_axis(rect.x, frame.x, frame.width, width),
        y: clamp_axis(rect.y, frame.y, frame.height, height),
        width,
        height,
    }
}

fn centered(frame: WindowRect, width: f32, height: f32) -> WindowRect {
    let width = width.clamp(MIN_WIDTH, frame.width.max(MIN_WIDTH));
    let height = height.clamp(MIN_HEIGHT, frame.height.max(MIN_HEIGHT));
    WindowRect {
        x: frame.x + (frame.width - width) / 2.0,
        y: frame.y + (frame.height - height) / 2.0,
        width,
        height,
    }
}

fn clamp_axis(value: f32, origin: f32, length: f32, size: f32) -> f32 {
    let max = origin + length - size;
    if max <= origin {
        origin
    } else {
        value.clamp(origin, max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: f32, height: f32) -> WindowRect {
        WindowRect {
            x: 0.0,
            y: 0.0,
            width,
            height,
        }
    }

    fn rect(x: f32, y: f32, width: f32, height: f32) -> WindowRect {
        WindowRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn keeps_a_fully_visible_frame_unchanged() {
        let restored = rect(100.0, 80.0, 1180.0, 800.0);
        assert_eq!(
            clamp_window_rect(restored, &[frame(1440.0, 900.0)]),
            restored
        );
    }

    #[test]
    fn slides_a_partially_offscreen_frame_back_inside() {
        // 1180 wide at x = 1000 leaves only 440 px on screen; slide to 1440 - 1180.
        let clamped = clamp_window_rect(rect(1000.0, 80.0, 1180.0, 800.0), &[frame(1440.0, 900.0)]);
        assert_eq!(clamped, rect(260.0, 80.0, 1180.0, 800.0));
    }

    #[test]
    fn centers_a_frame_from_a_removed_display() {
        let clamped = clamp_window_rect(
            rect(-5000.0, -5000.0, 1180.0, 800.0),
            &[frame(1440.0, 900.0)],
        );
        assert_eq!(clamped, rect(130.0, 50.0, 1180.0, 800.0));
    }

    #[test]
    fn centers_a_frame_that_barely_touches_the_screen() {
        // 100x100 of overlap is below the 200x150 usable minimum.
        let clamped =
            clamp_window_rect(rect(1380.0, 850.0, 1180.0, 800.0), &[frame(1440.0, 900.0)]);
        assert_eq!(clamped, rect(130.0, 50.0, 1180.0, 800.0));
    }

    #[test]
    fn grows_a_tiny_stored_size_to_the_minimum() {
        let clamped = clamp_window_rect(rect(100.0, 100.0, 400.0, 300.0), &[frame(1440.0, 900.0)]);
        assert_eq!(clamped, rect(100.0, 100.0, 900.0, 600.0));
    }

    #[test]
    fn caps_a_stored_size_larger_than_the_screen() {
        let clamped = clamp_window_rect(rect(50.0, 50.0, 2000.0, 1200.0), &[frame(1440.0, 900.0)]);
        assert_eq!(clamped, rect(0.0, 0.0, 1440.0, 900.0));
    }

    #[test]
    fn clamps_negative_coordinates_to_the_screen() {
        let clamped =
            clamp_window_rect(rect(-100.0, -50.0, 1180.0, 800.0), &[frame(1440.0, 900.0)]);
        assert_eq!(clamped, rect(0.0, 0.0, 1180.0, 800.0));
    }

    #[test]
    fn replaces_a_malformed_size_with_the_default() {
        let clamped =
            clamp_window_rect(rect(100.0, 80.0, f32::NAN, 700.0), &[frame(1440.0, 900.0)]);
        // The NaN width falls back to the default, the usable height is kept.
        assert_eq!(clamped, rect(100.0, 80.0, 1180.0, 700.0));

        let zero = clamp_window_rect(rect(100.0, 80.0, 0.0, 0.0), &[frame(1440.0, 900.0)]);
        assert_eq!(zero, rect(100.0, 80.0, 1180.0, 800.0));

        let infinite = clamp_window_rect(
            rect(f32::INFINITY, f32::NEG_INFINITY, 1180.0, 800.0),
            &[frame(1440.0, 900.0)],
        );
        assert_eq!(infinite, rect(0.0, 0.0, 1180.0, 800.0));
    }

    #[test]
    fn returns_the_default_size_without_any_frame() {
        assert_eq!(
            clamp_window_rect(rect(-5000.0, -5000.0, 1180.0, 800.0), &[]),
            rect(0.0, 0.0, DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );
    }

    #[test]
    fn ignores_malformed_screen_frames() {
        let broken = rect(f32::NAN, 0.0, 1440.0, 900.0);
        assert_eq!(
            clamp_window_rect(rect(100.0, 100.0, 1180.0, 800.0), &[broken]),
            rect(0.0, 0.0, DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );
    }

    #[test]
    fn uses_the_screen_the_frame_overlaps_most() {
        let primary = frame(1440.0, 900.0);
        let secondary = rect(1440.0, 0.0, 1920.0, 1080.0);
        // Straddling both screens, but 1180 wide starting at 1300 is mostly on
        // the secondary display and must stay there.
        let clamped = clamp_window_rect(rect(1300.0, 100.0, 1180.0, 800.0), &[primary, secondary]);
        assert_eq!(clamped, rect(1440.0, 100.0, 1180.0, 800.0));
    }
}
