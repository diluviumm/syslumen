# Configuration

Syslumen stores its preferences in `~/.config/syslumen/config.json`
(`$XDG_CONFIG_HOME` is honoured). The app writes the file itself; editing it by
hand is supported and the Settings screen (`s`) covers most of it.

Missing keys fall back to the defaults, so a partial file is fine.

The whole file can be exported and imported from Settings -> Settings file,
so a configuration can be backed up or shared between machines.

## Fields

| Key | Type | Meaning |
| --- | --- | --- |
| `density` | `"compact"` \| `"comfortable"` | Row height |
| `tooltip_delay_ms` | number | Delay before tooltips appear |
| `restore_last` | bool | Restore the last view on start (file, tab and filter) |
| `last_session` | object | Tab, filter, errors-only and duration of the last view |
| `last_file` | string \| null | Last opened trace |
| `recent_files` | string[] | Recent traces |
| `pinned_files` | string[] | Recent traces that are never trimmed or cleared |
| `scroll_positions` | map | File path -> top visible row, restored when the file is reopened |
| `saved_filters` | object[] | Named filters (`label`, `query`, `errors_only`, `min_duration_index`) |
| `bookmarks` | map | File name -> bookmarked event indices |
| `notes` | map | File name -> event index -> note |
| `font_size` | number | Table font size |
| `export_format` | `"csv"` \| `"json"` \| `"markdown"` \| `"html"` \| `"chrome"` | Default format of the Export menu (`chrome` is Chrome trace-event JSON) |
| `window_width`, `window_height` | number | Last window size |
| `window_x`, `window_y` | number | Last window position (absent until the window was moved) |
| `theme` | `"dark"` \| `"light"` \| `"highcontrast"` \| `"colorblind"` | Base palette (`colorblind` uses the Okabe-Ito hues) |
| `follow_system` | bool | Pick light/dark from the desktop color scheme at launch |
| `column_widths` | number[5] | time, pid, syscall, result, duration |
| `args_width` | number | Width of the args column |
| `detail_width` | number | Width of the event detail pane |
| `keymap` | map | Action id -> key, for shortcuts you changed |
| `palette_overrides` | map | Color role -> `"#rrggbb"` |

## Colors

Every visible color comes from one palette with 28 named roles
(`background`, `panel`, `text`, `muted`, `accent`, `button`, `error_text`,
`warning`, `cat_file`, ...). The Settings screen edits `accent`, `button`,
`error_text` and `warning`; any other role can be overridden by adding it to
`palette_overrides`:

```json
{
  "palette_overrides": {
    "button": "#ff8800",
    "background": "#101418"
  }
}
```

Unknown roles are ignored. The full role list is in `src/app/theme.rs`.

## Keyboard

`keymap` stores only the shortcuts you changed; everything else uses the
defaults shown in Settings -> Keyboard shortcuts. Reserved keys (arrows,
Enter, Esc, `1`-`5`, `j`, `k`) cannot be assigned.
