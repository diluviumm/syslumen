use super::*;

use syslumen::model::export::ExportFormat as LibraryExportFormat;

pub(super) use syslumen::model::export::html_escape;

#[cfg(test)]
pub(super) use syslumen::model::export::{csv_escape, json_escape, markdown_escape};

/// Writes the events at `indices` of `trace` in `format`.
///
/// The heavy lifting lives in the library (`model::export`); this wrapper only
/// maps the settings enum to the library one so the GUI and the CLI share it.
pub(super) fn write_export(
    out: &mut impl std::io::Write,
    format: ExportFormat,
    label: &str,
    trace: &Trace,
    indices: &[u32],
) -> std::io::Result<()> {
    let format = match format {
        ExportFormat::Csv => LibraryExportFormat::Csv,
        ExportFormat::Json => LibraryExportFormat::Json,
        ExportFormat::Markdown => LibraryExportFormat::Markdown,
        ExportFormat::Html => LibraryExportFormat::Html,
        ExportFormat::ChromeTrace => LibraryExportFormat::ChromeTrace,
    };
    syslumen::model::export::write_export(out, format, label, trace, indices)
}
