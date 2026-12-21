use super::*;

impl SyslumenApp {
    /// First event where the two traces differ, scanning at most 100k events.
    pub(super) fn sequence_divergence(&self) -> Option<(usize, String, String)> {
        const SCAN_LIMIT: usize = 100_000;
        let other = self.active_compare()?;
        let text = self.session.trace.text.as_str();
        let other_text = other.text.as_str();
        let mut index = 0;
        while index < self.session.trace.events.len()
            && index < other.events.len()
            && index < SCAN_LIMIT
        {
            let a = &self.session.trace.events[index];
            let b = &other.events[index];
            if a.name.as_str(text) != b.name.as_str(other_text)
                || a.args.as_str(text) != b.args.as_str(other_text)
            {
                return Some((
                    index,
                    format!("{} {}", a.name.as_str(text), a.args.as_str(text)),
                    format!(
                        "{} {}",
                        b.name.as_str(other_text),
                        b.args.as_str(other_text)
                    ),
                ));
            }
            index += 1;
        }
        if self.session.trace.events.len() == other.events.len() || index >= SCAN_LIMIT {
            None
        } else {
            Some((
                index,
                event_signature(self.session.trace.events.get(index), text),
                event_signature(other.events.get(index), other_text),
            ))
        }
    }

    /// Summary comparison plus aligned sequence diff, or `None` when nothing
    /// is compared yet or the background build has not finished.
    pub(super) fn diff_data(&self) -> Option<&DiffData> {
        let key = self.diff_key()?;
        self.caches.diff.ready(&key)
    }

    /// Starts the background build when the cached diff is stale.
    pub(super) fn prepare_diff(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.diff_key() else {
            return;
        };
        if self.caches.diff.ready(&key).is_some() || self.caches.diff.is_pending() {
            return;
        }
        self.caches.diff = cache::Derived::Pending;
        let base = self.session.trace.clone();
        let other = self
            .active_compare()
            .cloned()
            .expect("the key needs a comparison");
        cx.spawn(async move |this, cx| {
            let data = cx
                .background_executor()
                .spawn(async move { DiffData::compute(&base, &other) })
                .await;
            this.update(cx, |this, cx| {
                this.caches.diff.set(key, data);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn diff_key(&self) -> Option<(u64, usize)> {
        let other = self.active_compare()?;
        Some((self.session.trace_generation, Arc::as_ptr(other) as usize))
    }

    /// The comparison trace currently shown in the Diff tab.
    pub(super) fn active_compare(&self) -> Option<&Arc<Trace>> {
        self.session
            .compares
            .get(self.session.compare_active)
            .map(|(trace, _)| trace)
    }
}

impl SyslumenApp {
    pub(super) fn render_diff(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tip_compare = self.tip("Choose a second trace to compare against the open one.", cx);
        let focusable = !self.modal_open();
        let compare_entity = entity.clone();
        let compare_button = move || {
            let entity = compare_entity.clone();
            activate_button(
                div()
                    .id("compare-button")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(border()))
                    .bg(rgb(panel()))
                    .text_xs()
                    .hover(|style| style.bg(rgb(palette().hover)))
                    .tooltip(Self::tooltip_builder(tip_compare.clone()))
                    .tooltip_show_delay(Self::tooltip_delay()),
                entity.clone(),
                focusable,
                move |this, cx| this.pick_compare(cx),
            )
            .child("Compare with a trace...")
        };

        if self.session.compares.is_empty() {
            return div()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .size_full()
                .text_color(rgb(muted()))
                .child(
                    div()
                        .text_lg()
                        .text_color(rgb(text()))
                        .child("Compare two traces"),
                )
                .child(
                    div()
                        .text_xs()
                        .child("Open a second trace to see per-syscall differences."),
                )
                .child(compare_button())
                .into_any_element();
        }
        let label = self
            .session
            .compares
            .get(self.session.compare_active)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| "comparison".into());
        let divergence = self.sequence_divergence();
        self.prepare_diff(cx);
        let Some(data) = self.diff_data() else {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(rgb(muted()))
                .child("Computing the diff...")
                .into_any_element();
        };

        let rows = &data.rows;
        let only_changed = self.ui.diff_only_changed;
        let filter_query = self.session.query.to_ascii_lowercase();
        let header = div()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .border_b_1()
            .border_color(rgb(border()))
            .child(div().text_sm().child(format!("Diff against {label}")))
            .child(
                div().flex().items_center().gap_1().children(
                    self.session
                        .compares
                        .iter()
                        .enumerate()
                        .map(|(index, (_, chip_label))| {
                            activate_button(
                                div()
                                    .id(("compare-chip", index))
                                    .debug_selector(move || format!("compare-chip-{index}"))
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(rgb(if index == self.session.compare_active {
                                        accent()
                                    } else {
                                        border()
                                    }))
                                    .text_xs()
                                    .hover(|style| style.bg(rgb(palette().hover)))
                                    .child(chip_label.clone()),
                                entity.clone(),
                                focusable,
                                move |this, cx| {
                                    this.session.compare_active = index;
                                    this.ui.diff_hunk = None;
                                    cx.notify();
                                },
                            )
                        }),
                ),
            )
            .child(compare_button())
            .child(
                activate_button(
                    div()
                        .id("clear-compare")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(border()))
                        .text_xs()
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity.clone(),
                    focusable,
                    |this, cx| {
                        this.session.compares.remove(this.session.compare_active);
                        this.session.compare_active = this
                            .session
                            .compare_active
                            .min(this.session.compares.len().saturating_sub(1));
                        this.caches.diff = cache::Derived::default();
                        this.ui.diff_hunk = None;
                        if this.session.compares.is_empty() {
                            this.ui.tab = Tab::Events;
                        }
                        cx.notify();
                    },
                )
                .child("clear"),
            )
            .child(
                activate_button(
                    div()
                        .id("diff-only-changed")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(if only_changed { accent() } else { border() }))
                        .text_xs()
                        .text_color(rgb(if only_changed { accent() } else { muted() }))
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity.clone(),
                    focusable,
                    |this, cx| {
                        this.ui.diff_only_changed = !this.ui.diff_only_changed;
                        cx.notify();
                    },
                )
                .aria_label("Show only the syscalls that differ")
                .child(if only_changed {
                    "only changed: on"
                } else {
                    "only changed"
                }),
            )
            .child(
                activate_button(
                    div()
                        .id("diff-export")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(rgb(border()))
                        .text_xs()
                        .text_color(rgb(muted()))
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity.clone(),
                    focusable,
                    |this, cx| this.export_diff(cx),
                )
                .aria_label("Export the diff as JSON")
                .child("export JSON"),
            );

        let sequence_note = match divergence {
            None => div()
                .px_3()
                .py_2()
                .text_xs()
                .text_color(rgb(accent()))
                .child("No sequence difference in the first 100k events."),
            Some((index, a, b)) => div()
                .flex()
                .flex_col()
                .gap_1()
                .px_3()
                .py_2()
                .text_xs()
                .child(format!("First sequence difference at event #{}", index + 1))
                .child(div().text_color(rgb(muted())).child(format!("this:  {a}")))
                .child(div().text_color(rgb(muted())).child(format!("other: {b}"))),
        };

        let table_header = div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_1()
            .text_xs()
            .text_color(rgb(muted()))
            .border_b_1()
            .border_color(rgb(border()))
            .child(div().w(px(180.)).child("syscall"))
            .child(div().w(px(72.)).text_right().child("this"))
            .child(div().w(px(72.)).text_right().child("other"))
            .child(div().w(px(72.)).text_right().child("delta"))
            .child(div().w(px(96.)).text_right().child("this time"))
            .child(div().w(px(96.)).text_right().child("other time"))
            .child(div().flex_1().text_right().child("errors"));

        let table = div()
            .id("diff-table")
            .flex()
            .flex_col()
            .flex_1()
            .overflow_y_scroll()
            .children(
                rows.iter()
                    .filter(|row| filter_query.is_empty() || contains_ci(&row.name, &filter_query))
                    .filter(|row| !only_changed || row.changed())
                    .map(|row| {
                        let delta = row.base_calls as i64 - row.other_calls as i64;
                        let error_delta = row.base_errors as i64 - row.other_errors as i64;
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_3()
                            .py_1()
                            .text_xs()
                            .border_b_1()
                            .border_color(rgb(palette().surface))
                            .child(div().w(px(180.)).truncate().child(row.name.clone()))
                            .child(
                                div()
                                    .w(px(72.))
                                    .text_right()
                                    .child(row.base_calls.to_string()),
                            )
                            .child(
                                div()
                                    .w(px(72.))
                                    .text_right()
                                    .child(row.other_calls.to_string()),
                            )
                            .child(
                                div()
                                    .w(px(72.))
                                    .text_right()
                                    .text_color(rgb(if delta > 0 {
                                        accent()
                                    } else if delta < 0 {
                                        muted()
                                    } else {
                                        text()
                                    }))
                                    .child(format!("{delta:+}")),
                            )
                            .child(
                                div()
                                    .w(px(96.))
                                    .text_right()
                                    .child(Self::format_dur(Some(row.base_ns))),
                            )
                            .child(
                                div()
                                    .w(px(96.))
                                    .text_right()
                                    .child(Self::format_dur(Some(row.other_ns))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .text_right()
                                    .text_color(rgb(if error_delta > 0 {
                                        error_text()
                                    } else {
                                        muted()
                                    }))
                                    .child(format!("{error_delta:+}")),
                            )
                    }),
            );

        let hunks = data.hunk_starts();
        let cursor = self.ui.diff_hunk.filter(|&k| k < hunks.len());
        let start = cursor.map(|k| hunks[k]).unwrap_or(0);
        let hunk_label = match cursor {
            Some(k) => format!("hunk {}/{}", k + 1, hunks.len()),
            None => format!("{} hunks", hunks.len()),
        };
        let prev = cursor
            .map(|k| k.saturating_sub(1))
            .unwrap_or(hunks.len().saturating_sub(1));
        let next = cursor
            .map(|k| (k + 1).min(hunks.len().saturating_sub(1)))
            .unwrap_or(0);
        let mut nav = div().flex().items_center().gap_1();
        if !hunks.is_empty() {
            nav = nav
                .child(
                    activate_button(
                        div()
                            .id("diff-prev-hunk")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(border()))
                            .text_xs()
                            .hover(|style| style.bg(rgb(palette().hover))),
                        entity.clone(),
                        focusable,
                        move |this, cx| {
                            this.ui.diff_hunk = Some(prev);
                            cx.notify();
                        },
                    )
                    .aria_label("Jump to the previous changed block")
                    .child("prev"),
                )
                .child(
                    activate_button(
                        div()
                            .id("diff-next-hunk")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(border()))
                            .text_xs()
                            .hover(|style| style.bg(rgb(palette().hover))),
                        entity.clone(),
                        focusable,
                        move |this, cx| {
                            this.ui.diff_hunk = Some(next);
                            cx.notify();
                        },
                    )
                    .aria_label("Jump to the next changed block")
                    .child("next"),
                )
                .child(div().px_1().child(hunk_label));
            if cursor.is_some() {
                nav = nav.child(
                    activate_button(
                        div()
                            .id("diff-top-hunk")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(border()))
                            .text_xs()
                            .hover(|style| style.bg(rgb(palette().hover))),
                        entity.clone(),
                        focusable,
                        |this, cx| {
                            this.ui.diff_hunk = None;
                            cx.notify();
                        },
                    )
                    .aria_label("Show the sequence from the top")
                    .child("top"),
                );
            }
        }

        let sequence_section = div()
            .flex()
            .flex_col()
            .border_t_1()
            .border_color(rgb(border()))
            .child(
                div()
                    .px_3()
                    .py_1()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child(format!(
                        "Sequence diff: {} events aligned{}",
                        data.compared,
                        if data.sequence_truncated {
                            " (truncated)"
                        } else {
                            ""
                        }
                    ))
                    .child(div().flex_1())
                    .child(nav),
            )
            .child(
                div()
                    .id("sequence-diff")
                    .flex()
                    .flex_col()
                    .max_h(px(200.))
                    .overflow_y_scroll()
                    .px_3()
                    .pb_2()
                    .children(if start > 0 {
                        Some(
                            div()
                                .text_xs()
                                .text_color(rgb(muted()))
                                .child(format!("... {start} lines above (top shows all)")),
                        )
                    } else {
                        None
                    })
                    .children(data.sequence.iter().skip(start).map(|line| {
                        match line {
                            DiffLine::Equal { len } => div()
                                .text_xs()
                                .text_color(rgb(muted()))
                                .child(format!("= {len} unchanged")),
                            DiffLine::Removed { index, text } => div()
                                .text_xs()
                                .text_color(rgb(error_text()))
                                .child(format!("- #{} {text}", index + 1)),
                            DiffLine::Added { index, text } => div()
                                .text_xs()
                                .text_color(rgb(accent()))
                                .child(format!("+ #{} {text}", index + 1)),
                            DiffLine::Note(note) => div()
                                .text_xs()
                                .text_color(rgb(palette().warning))
                                .child(note.clone()),
                        }
                    })),
            );

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(header)
            .child(sequence_note)
            .child(table_header)
            .child(table)
            .child(sequence_section)
            .into_any_element()
    }
}

impl SyslumenApp {
    /// Saves the diff (rows and aligned sequence) as JSON.
    pub(super) fn export_diff(&mut self, cx: &mut Context<Self>) {
        let Some(data) = self.diff_data() else {
            self.set_status("Nothing to export yet: open a second trace first.", cx);
            return;
        };
        let label = self
            .session
            .compares
            .get(self.session.compare_active)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| "comparison".into());
        let rows: Vec<serde_json::Value> = data
            .rows
            .iter()
            .map(|row| {
                serde_json::json!({
                    "name": row.name.clone(),
                    "base_calls": row.base_calls,
                    "other_calls": row.other_calls,
                    "base_ns": row.base_ns,
                    "other_ns": row.other_ns,
                    "base_errors": row.base_errors,
                    "other_errors": row.other_errors,
                })
            })
            .collect();
        let sequence: Vec<String> = data
            .sequence
            .iter()
            .map(|line| match line {
                DiffLine::Equal { len } => format!("= {len} unchanged"),
                DiffLine::Removed { index, text } => format!("- #{} {text}", index + 1),
                DiffLine::Added { index, text } => format!("+ #{} {text}", index + 1),
                DiffLine::Note(note) => note.clone(),
            })
            .collect();
        let payload = serde_json::json!({
            "against": label,
            "compared": data.compared,
            "sequence_truncated": data.sequence_truncated,
            "rows": rows,
            "sequence": sequence,
        });
        let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
        self.save_json_file(
            "Export diff",
            "syslumen-diff.json",
            text,
            "Exported diff to",
            cx,
        );
    }
}
