//! Column widths for the event table: fitting stored widths into the window
//! and the limit a dragged column may grow to.

pub(super) const MIN_COLUMN_WIDTH: f32 = 40.0;
pub(super) const MAX_COLUMN_WIDTH: f32 = 1200.0;
/// The args column never shrinks below this, so its header cannot collapse.
pub(super) const ARGS_MIN_WIDTH: f32 = 160.0;
pub(super) const COLUMN_GAP: f32 = 8.0;
pub(super) const COLUMN_PADDING: f32 = 16.0;

pub(super) fn available_width(window_width: f32) -> f32 {
    (window_width - 5.0 * COLUMN_GAP - COLUMN_PADDING).max(200.0)
}

/// Fits the stored widths into the window, keeping args readable.
pub(super) fn fit_columns(widths: [f32; 5], args_width: f32, window_width: f32) -> ([f32; 5], f32) {
    let available = available_width(window_width);
    let total: f32 = widths.iter().sum::<f32>() + args_width;
    if total <= available {
        return (widths, args_width);
    }
    let scale = available / total;
    let mut args = args_width * scale;
    let mut fixed_scale = scale;
    if args < ARGS_MIN_WIDTH {
        args = ARGS_MIN_WIDTH;
        let fixed: f32 = widths.iter().sum();
        fixed_scale = ((available - args) / fixed).max(0.0);
    }
    let widths = widths.map(|width| (width * fixed_scale).max(MIN_COLUMN_WIDTH));
    (widths, args)
}

/// Widest a column may become while the table still fits the window.
pub(super) fn column_limit(
    window_width: f32,
    widths: &[f32; 5],
    args_width: f32,
    index: usize,
) -> f32 {
    let mut others: f32 = widths
        .iter()
        .enumerate()
        .filter(|(position, _)| *position != index)
        .map(|(_, width)| *width)
        .sum();
    let reserve = if index == 5 {
        0.0
    } else {
        others += args_width;
        ARGS_MIN_WIDTH
    };
    (available_width(window_width) - reserve - others).max(MIN_COLUMN_WIDTH)
}
