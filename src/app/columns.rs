//! Column widths for the event table: fitting stored widths into the window
//! and the limit a dragged column may grow to.

use crate::settings::ColumnId;

pub(super) const MIN_COLUMN_WIDTH: f32 = 40.0;
pub(super) const MAX_COLUMN_WIDTH: f32 = 1200.0;
/// The args column never shrinks below this, so its header cannot collapse.
pub(super) const ARGS_MIN_WIDTH: f32 = 160.0;
/// The optional source-file column has a fixed width.
pub(super) const FILE_COLUMN_WIDTH: f32 = 96.0;
pub(super) const COLUMN_GAP: f32 = 8.0;
pub(super) const COLUMN_PADDING: f32 = 16.0;

pub(super) fn available_width(window_width: f32, column_count: usize) -> f32 {
    let gaps = column_count.saturating_sub(1) as f32 * COLUMN_GAP;
    (window_width - gaps - COLUMN_PADDING).max(200.0)
}

/// Fits the stored widths into the window, keeping args readable. Hidden
/// columns keep a zero width and take no share of the window.
pub(super) fn fit_columns(
    widths: [f32; 5],
    args_width: f32,
    window_width: f32,
    columns: &[ColumnId],
) -> ([f32; 5], f32) {
    let mut widths = widths;
    for (slot, column) in [
        ColumnId::Time,
        ColumnId::Pid,
        ColumnId::Syscall,
        ColumnId::Result,
        ColumnId::Duration,
    ]
    .into_iter()
    .enumerate()
    {
        if !columns.contains(&column) {
            widths[slot] = 0.0;
        }
    }
    let args_visible = columns.contains(&ColumnId::Args);
    let args_width = if args_visible { args_width } else { 0.0 };
    let file_width = if columns.contains(&ColumnId::File) {
        FILE_COLUMN_WIDTH
    } else {
        0.0
    };
    let available = (available_width(window_width, columns.len().max(1)) - file_width).max(200.0);
    let total: f32 = widths.iter().sum::<f32>() + args_width;
    if total <= available {
        return (widths, args_width);
    }
    let scale = available / total;
    let mut args = args_width * scale;
    let mut fixed_scale = scale;
    if args_visible && args < ARGS_MIN_WIDTH {
        args = ARGS_MIN_WIDTH;
        let fixed: f32 = widths.iter().sum();
        fixed_scale = ((available - args) / fixed).max(0.0);
    }
    let widths = widths.map(|width| {
        if width > 0.0 {
            (width * fixed_scale).max(MIN_COLUMN_WIDTH)
        } else {
            0.0
        }
    });
    (widths, args)
}

/// Widest a column may become while the table still fits the window.
pub(super) fn column_limit(
    window_width: f32,
    widths: &[f32; 5],
    args_width: f32,
    index: usize,
    columns: &[ColumnId],
) -> f32 {
    let mut others: f32 = widths
        .iter()
        .enumerate()
        .filter(|(position, _)| *position != index)
        .map(|(_, width)| *width)
        .sum();
    let args_visible = columns.contains(&ColumnId::Args);
    let reserve = if index == 5 || !args_visible {
        0.0
    } else {
        others += args_width;
        ARGS_MIN_WIDTH
    };
    let file_width = if columns.contains(&ColumnId::File) {
        FILE_COLUMN_WIDTH
    } else {
        0.0
    };
    (available_width(window_width, columns.len().max(1)) - file_width - reserve - others)
        .max(MIN_COLUMN_WIDTH)
}
