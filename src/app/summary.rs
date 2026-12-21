use super::*;

/// A column the Summary table can be sorted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SummaryColumn {
    Calls,
    Total,
    P95,
    Errors,
}

impl SummaryColumn {
    fn value(self, row: &NameAgg) -> u64 {
        match self {
            Self::Calls => row.count as u64,
            Self::Total => row.total_ns,
            Self::P95 => row.percentile(0.95),
            Self::Errors => row.errors as u64,
        }
    }
}

/// The summary rows in display order (the model order when no sort is set).
fn ordered_rows(rows: &[NameAgg], sort: Option<(SummaryColumn, bool)>) -> Vec<&NameAgg> {
    let mut ordered: Vec<&NameAgg> = rows.iter().collect();
    if let Some((column, ascending)) = sort {
        ordered.sort_by(|a, b| {
            let ordering = column
                .value(a)
                .cmp(&column.value(b))
                .then_with(|| a.name.cmp(&b.name));
            if ascending {
                ordering
            } else {
                ordering.reverse()
            }
        });
    }
    ordered
}

impl SyslumenApp {
    pub(super) fn render_summary(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.session.summary.by_name.is_empty() {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(muted()))
                        .child("No syscall events to summarize"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette().muted_dim))
                        .child("Open another trace, or switch to the Events tab."),
                )
                .into_any_element();
        }
        let tip = self.tip("Click to show only this syscall in the events table.", cx);
        let max_count = self
            .session
            .summary
            .by_name
            .iter()
            .map(|a| a.count)
            .max()
            .unwrap_or(1)
            .max(1) as f32;
        let summary_sort = self.ui.summary_sort;
        let limit = self.ui.summary_limit;
        let shown: Vec<NameAgg> = ordered_rows(&self.session.summary.by_name, summary_sort)
            .into_iter()
            .take(limit)
            .cloned()
            .collect();
        let marker = |column: SummaryColumn| match summary_sort {
            Some((active, ascending)) if active == column => {
                if ascending {
                    " ^"
                } else {
                    " v"
                }
            }
            _ => "",
        };
        let limit_label = if limit == usize::MAX {
            "top: all".to_owned()
        } else {
            format!("top: {limit}")
        };
        let focusable = !self.modal_open();

        // If the trace also contains strace's own -c table, compare it with
        // the computed summary: a disagreement means one of the two is
        // wrong, and hiding that would be dishonest.
        let strace_c_note = self
            .caches
            .strace_c
            .get(self.session.trace_generation, || {
                syslumen::model::summary::parse_strace_c(self.session.trace.text.as_str())
            })
            .as_ref()
            .map(|table| self.session.summary.strace_c_note(table));

        let mut rows = div()
            .id("summary-scroll")
            .flex()
            .flex_col()
            .gap_1()
            .p_3()
            .flex_1()
            .w_full()
            .overflow_y_scroll();
        rows = rows.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pb_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(div().text_sm().child("Syscalls ranked by number of calls"))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .child(
                                    activate_button(
                                        div()
                                            .id("summary-limit")
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(rgb(border()))
                                            .text_xs()
                                            .text_color(rgb(muted()))
                                            .hover(|style| style.bg(rgb(palette().hover))),
                                        entity.clone(),
                                        !self.modal_open(),
                                        |this, cx| {
                                            this.ui.summary_limit = match this.ui.summary_limit {
                                                10 => 40,
                                                40 => 100,
                                                100 => usize::MAX,
                                                _ => 10,
                                            };
                                            cx.notify();
                                        },
                                    )
                                    .aria_label("How many syscall rows to show")
                                    .child(limit_label),
                                )
                                .child(
                                    activate_button(
                                        div()
                                            .id("summary-export")
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(rgb(border()))
                                            .text_xs()
                                            .text_color(rgb(muted()))
                                            .hover(|style| style.bg(rgb(palette().hover))),
                                        entity.clone(),
                                        !self.modal_open(),
                                        |this, cx| this.export_summary(cx),
                                    )
                                    .aria_label("Export the summary as JSON")
                                    .child("export JSON"),
                                )
                                .child(
                                    activate_button(
                                        div()
                                            .id("summary-copy-c")
                                            .px_2()
                                            .py_1()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(rgb(border()))
                                            .text_xs()
                                            .text_color(rgb(muted()))
                                            .hover(|style| style.bg(rgb(palette().hover))),
                                        entity.clone(),
                                        !self.modal_open(),
                                        |this, cx| {
                                            let table = this.session.summary.as_strace_c();
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                table,
                                            ));
                                            this.set_status(
                                                "Copied the summary as strace -c.",
                                                cx,
                                            );
                                        },
                                    )
                                    .aria_label("Copy the summary in strace -c format")
                                    .child("copy -c"),
                                ),
                        ),
                )
                .child(
                    div().text_xs().text_color(rgb(muted())).child(
                        "Time is the sum of the syscall durations, p95 is approximate (log2 buckets). Errors are calls that returned -1.",
                    ),
                ),
        );
        if let Some(note) = strace_c_note {
            rows = rows.child(div().pt_1().text_xs().text_color(rgb(muted())).child(note));
        }
        let insights = self.caches.insights.get(self.session.trace_generation, || {
            insights::build(&self.session.trace)
        });
        if !insights.is_empty() {
            let findings: Vec<String> = insights.iter().map(|i| i.text.clone()).collect();
            rows = rows.child(
                div()
                    .pt_3()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_sm().child("What stands out"))
                    .child(
                        activate_button(
                            div()
                                .id("insights-copy")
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
                            move |this, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    findings.join("\n"),
                                ));
                                this.set_status("Copied the findings.", cx);
                            },
                        )
                        .aria_label("Copy the findings as text")
                        .child("copy"),
                    ),
            );
            for insight in insights {
                rows = rows.child(
                    div()
                        .flex()
                        .gap_2()
                        .text_xs()
                        .child(div().text_color(rgb(accent())).child("-"))
                        .child(div().flex_1().child(insight.text.clone())),
                );
            }
        }
        let futex = self.caches.futex.get(self.session.trace_generation, || {
            insights::futex_contention(&self.session.trace, 10)
        });
        if !futex.is_empty() {
            rows = rows.child(div().pt_3().text_sm().child("Futex contention"));
            for (position, wait) in futex.iter().enumerate() {
                let addr = wait.addr.clone();
                rows = rows.child(
                    activate_button(
                        div()
                            .id(("futex", position as u32))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .rounded_sm()
                            .px_1()
                            .hover(|style| style.bg(rgb(palette().hover))),
                        entity.clone(),
                        focusable,
                        move |this, _cx| {
                            this.session.query = format!("futex {addr}");
                            this.apply_filter();
                            this.ui.tab = Tab::Events;
                        },
                    )
                    .focus(|style| style.border_color(rgb(accent())).bg(rgb(palette().hover)))
                    .aria_label(format!("Filter the events of futex address {}", wait.addr))
                    .child(div().w(px(140.)).child(wait.addr.clone()))
                    .child(div().w(px(80.)).child(format!("{} waits", wait.waits)))
                    .child(div().w(px(90.)).child(format!("{} threads", wait.threads)))
                    .child(
                        div()
                            .text_color(rgb(accent()))
                            .child(Self::format_dur(Some(wait.total_ns))),
                    ),
                );
            }
        }
        rows = rows.child(
            div()
                .pt_3()
                .flex()
                .items_center()
                .justify_between()
                .child(div().text_sm().child("Slowest calls"))
                .child(
                    activate_button(
                        div()
                            .id("slowest-waiting")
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
                        |this, cx| {
                            this.ui.show_waiting = !this.ui.show_waiting;
                            cx.notify();
                        },
                    )
                    .aria_label("Show or hide the waiting calls (futex, poll, sleep)")
                    .child(if self.ui.show_waiting {
                        "waiting: shown"
                    } else {
                        "waiting: hidden"
                    }),
                ),
        );
        if self.session.slowest.is_empty() && self.session.slowest_waiting.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("No durations recorded."),
            );
        }
        let waiting: &[u32] = if self.ui.show_waiting {
            &self.session.slowest_waiting
        } else {
            &[]
        };
        for &index in self.session.slowest.iter().chain(waiting) {
            let event = &self.session.trace.events[index as usize];
            let text = self.session.trace.text.as_str();
            let name = event.name.as_str(text).to_owned();
            let is_wait = insights::is_waiting(&name);
            let duration = Self::format_dur(event.dur_ns);
            let when = Self::format_time(event.t_ns);
            rows = rows.child(
                activate_button(
                    div()
                        .id(("slowest", index))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .rounded_sm()
                        .px_1()
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity.clone(),
                    focusable,
                    move |this, _cx| {
                        this.ui.selected = Some(index as usize);
                        this.ui.tab = Tab::Events;
                    },
                )
                .focus(|style| style.border_color(rgb(accent())).bg(rgb(palette().hover)))
                .aria_label(format!("Open event {index} in the table"))
                .child(div().w(px(80.)).text_color(rgb(muted())).child(when))
                .child(div().w(px(140.)).truncate().child(name))
                .child(
                    div()
                        .w(px(80.))
                        .text_right()
                        .text_color(if is_wait { rgb(muted()) } else { rgb(accent()) })
                        .child(duration),
                ),
            );
        }
        rows = rows.child(div().pt_3().text_sm().child("Errors by errno"));
        if self.session.errno_counts.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("No failed calls."),
            );
        }
        for (position, (name, count)) in self.session.errno_counts.iter().enumerate() {
            let query = format!("errno:{name}");
            rows = rows.child(
                activate_button(
                    div()
                        .id(("errno", position as u32))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .rounded_sm()
                        .px_1()
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity.clone(),
                    !self.modal_open(),
                    move |this, _cx| {
                        this.session.query = query.clone();
                        this.apply_filter();
                        this.ui.tab = Tab::Events;
                    },
                )
                .focus(|style| style.border_color(rgb(accent())).bg(rgb(palette().hover)))
                .aria_label(format!("Filter by errno {name}"))
                .child(div().w(px(140.)).child(name.clone()))
                .child(div().text_color(rgb(error_text())).child(count.to_string()))
                .child(
                    div()
                        .flex_1()
                        .text_color(rgb(muted()))
                        .child(syslumen::model::errno_description(name).unwrap_or("")),
                ),
            );
        }
        let sort_cell = |label: &'static str, column: SummaryColumn, width: f32| {
            activate_button(
                div()
                    .id(format!("summary-sort-{label}"))
                    .w(px(width))
                    .text_right()
                    .rounded_sm()
                    .hover(|style| style.bg(rgb(palette().hover))),
                entity.clone(),
                focusable,
                move |this, cx| {
                    this.ui.summary_sort = match this.ui.summary_sort {
                        Some((active, ascending)) if active == column => {
                            if ascending {
                                Some((column, false))
                            } else {
                                None
                            }
                        }
                        _ => Some((column, true)),
                    };
                    cx.notify();
                },
            )
            .aria_label(format!("Sort by {label}"))
            .child(format!("{label}{}", marker(column)))
        };
        let generation = self.session.trace_generation;
        rows = rows.child(div().pt_3().text_sm().child("Retry loops"));
        let loops: Vec<(u32, String, usize, usize)> = self
            .caches
            .retry_loops
            .get(generation, || trace_ops::retry_loops(&self.session.trace))
            .clone();
        if loops.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("No failing call repeated back to back (3 or more)."),
            );
        }
        for (pid, name, count, first) in &loops {
            let (pid, count, first) = (*pid, *count, *first);
            let name = name.clone();
            rows = rows.child(
                activate_button(
                    div()
                        .id(("retry-loop", first))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .rounded_sm()
                        .px_1()
                        .hover(|style| style.bg(rgb(palette().hover))),
                    entity.clone(),
                    focusable,
                    move |this, _cx| {
                        this.ui.selected = Some(first);
                        this.ui.tab = Tab::Events;
                    },
                )
                .aria_label(format!("Show the {count} repeated {name} calls"))
                .child(
                    div()
                        .w(px(48.))
                        .text_right()
                        .text_color(rgb(palette().warning))
                        .child(format!("{count}x")),
                )
                .child(div().w(px(140.)).truncate().child(name))
                .child(div().text_color(rgb(muted())).child(format!("pid {pid}"))),
            );
        }
        rows = rows.child(
            div()
                .pt_3()
                .text_sm()
                .child("Wall time: blocked vs working"),
        );
        let (blocked, working) = *self
            .caches
            .wall_time
            .get(generation, || trace_ops::wall_time(&self.session.trace));
        let total = blocked.saturating_add(working);
        let pct = if total == 0 {
            0.0
        } else {
            100.0 * blocked as f64 / total as f64
        };
        rows = rows.child(div().text_xs().text_color(rgb(muted())).child(format!(
            "{pct:.1}% of the time was spent waiting ({} blocked, {} working). futex, poll, epoll, sleep and wait calls count as blocked.",
            Self::format_dur(Some(blocked)),
            Self::format_dur(Some(working)),
        )));
        rows = rows.child(
            div()
                .flex()
                .gap_2()
                .text_xs()
                .text_color(rgb(muted()))
                .pb_1()
                .child(div().w(px(140.)).child("syscall"))
                .child(div().w(px(180.)).child("share"))
                .child(sort_cell("calls", SummaryColumn::Calls, 60.))
                .child(sort_cell("total time", SummaryColumn::Total, 80.))
                .child(sort_cell("p95", SummaryColumn::P95, 70.))
                .child(sort_cell("errors", SummaryColumn::Errors, 50.)),
        );
        for (index, agg) in shown.iter().enumerate() {
            let frac = agg.count as f32 / max_count;
            let name = agg.name.clone();
            let row_text = format!(
                "{} calls={} total={} p95={} errors={}",
                agg.name,
                agg.count,
                Self::format_dur(Some(agg.total_ns)),
                Self::format_dur(Some(agg.percentile(0.95))),
                agg.errors
            );
            rows = rows.child(
                activate_button(
                    div()
                        .id(("summary-row", index))
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .rounded_sm()
                        .px_1()
                        .hover(|style| style.bg(rgb(palette().hover)))
                        .tooltip(Self::tooltip_builder(tip.clone()))
                        .tooltip_show_delay(Self::tooltip_delay()),
                    entity.clone(),
                    !self.modal_open(),
                    move |this, _cx| {
                        this.session.query = name.clone();
                        this.apply_filter();
                        this.ui.tab = Tab::Events;
                    },
                )
                .focus(|style| style.border_color(rgb(accent())).bg(rgb(palette().hover)))
                .aria_label(format!("Filter by syscall {}", agg.name))
                .child(div().w(px(140.)).truncate().child(agg.name.clone()))
                .child(
                    div()
                        .w(px(180.))
                        .h(px(8.))
                        .bg(rgb(palette().surface))
                        .rounded_sm()
                        .child(
                            div()
                                .h_full()
                                .w(px(180. * frac))
                                .bg(rgb(accent()))
                                .rounded_sm(),
                        ),
                )
                .child(div().w(px(60.)).text_right().child(agg.count.to_string()))
                .child(
                    div()
                        .w(px(80.))
                        .text_right()
                        .child(Self::format_dur(Some(agg.total_ns))),
                )
                .child(
                    div()
                        .w(px(70.))
                        .text_right()
                        .text_color(rgb(muted()))
                        .child(Self::format_dur(Some(agg.percentile(0.95)))),
                )
                .child(
                    div()
                        .w(px(50.))
                        .text_right()
                        .text_color(if agg.errors > 0 {
                            rgb(error_text())
                        } else {
                            rgb(muted())
                        })
                        .child(agg.errors.to_string()),
                )
                .child({
                    // Latency distribution: one bar per log2 bucket.
                    let max = agg.histogram().iter().copied().max().unwrap_or(0).max(1);
                    div()
                        .w(px(80.))
                        .h(px(12.))
                        .flex()
                        .items_end()
                        .gap(px(1.))
                        .children(agg.histogram().iter().take(20).map(|&count| {
                            div()
                                .flex_1()
                                .h(px(2. + 10. * count as f32 / max as f32))
                                .rounded_t_sm()
                                .bg(rgb(if count > 0 {
                                    palette().accent
                                } else {
                                    palette().surface
                                }))
                        }))
                })
                .child(
                    activate_button(
                        div()
                            .id(("summary-copy", index))
                            .px_1()
                            .rounded_sm()
                            .text_color(rgb(muted()))
                            .hover(|style| style.bg(rgb(palette().hover))),
                        entity.clone(),
                        !self.modal_open(),
                        move |this, cx| {
                            cx.stop_propagation();
                            cx.write_to_clipboard(ClipboardItem::new_string(row_text.clone()));
                            this.set_status("Copied the summary row.", cx);
                        },
                    )
                    .aria_label(format!("Copy the row of {}", agg.name))
                    .child("copy"),
                ),
            );
        }
        let process_tree = self
            .caches
            .process_tree
            .get(generation, || proctree::build(&self.session.trace));
        rows = rows.child(div().pt_3().text_sm().child("Processes"));
        if process_tree.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("No processes in this trace."),
            );
        }
        for row in Self::process_rows(process_tree, 0).into_iter().take(200) {
            rows = rows.child(row);
        }

        let exec_times = self.caches.exec_times.get(generation, || {
            trace_ops::time_per_executable(&self.session.trace)
        });
        rows = rows.child(div().pt_3().text_sm().child("Time per executable"));
        if exec_times.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("No execve events in this trace."),
            );
        }
        for (name, total, calls) in exec_times.iter().take(15) {
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .text_xs()
                    .child(div().w(px(160.)).truncate().child(name.clone()))
                    .child(
                        div()
                            .w(px(90.))
                            .text_right()
                            .text_color(rgb(accent()))
                            .child(Self::format_dur(Some(*total))),
                    )
                    .child(
                        div()
                            .text_color(rgb(muted()))
                            .child(format!("{calls} calls")),
                    ),
            );
        }

        rows = rows.child(div().pt_3().text_sm().child(format!(
            "Open calls at the end ({})",
            self.session.trace.stats.open_at_end
        )));
        if self.session.trace.stats.open_at_end == 0
            && self.session.trace.stats.unmatched_resumed == 0
        {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("Every unfinished call was resumed."),
            );
        } else {
            rows = rows.child(div().text_xs().text_color(rgb(muted())).child(format!(
                "{} never resumed, {} resumes without an open call.",
                self.session.trace.stats.open_at_end, self.session.trace.stats.unmatched_resumed
            )));
            let open_calls = self
                .session
                .trace
                .events
                .iter()
                .enumerate()
                .filter(|(_, event)| {
                    event.flags.contains(EventFlags::UNFINISHED)
                        && !event.flags.contains(EventFlags::PAIRED)
                })
                .map(|(index, _)| index)
                .take(20);
            for index in open_calls {
                let event = &self.session.trace.events[index];
                let text = self.session.trace.text.as_str();
                let when = Self::format_time(event.t_ns);
                let name = event.name.as_str(text).to_owned();
                let args = event.args.as_str(text).to_owned();
                rows = rows.child(
                    activate_button(
                        div()
                            .id(("open-call", index))
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .rounded_sm()
                            .px_1()
                            .hover(|style| style.bg(rgb(palette().hover))),
                        entity.clone(),
                        !self.modal_open(),
                        move |this, _cx| {
                            this.ui.selected = Some(index);
                            this.ui.tab = Tab::Events;
                        },
                    )
                    .aria_label(format!("Open call {name} in the table"))
                    .child(div().w(px(80.)).text_color(rgb(muted())).child(when))
                    .child(div().w(px(140.)).truncate().child(name))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_color(rgb(muted()))
                            .child(args),
                    ),
                );
            }
        }

        rows = rows.child(div().pt_3().text_sm().child(format!(
            "Unparsed lines ({})",
            self.session.trace.stats.unparsed
        )));
        if self.session.trace.unparsed_lines.is_empty() {
            rows = rows.child(div().text_xs().text_color(rgb(muted())).child(
                if self.session.trace.stats.unparsed > 0 {
                    "Too many to record individually."
                } else {
                    "Every line was parsed."
                },
            ));
        }
        for line in self.session.trace.unparsed_lines.iter().take(100) {
            let text = line.raw.as_str(self.session.trace.text.as_str());
            rows = rows.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .text_xs()
                    .child(
                        div()
                            .w(px(150.))
                            .flex_shrink_0()
                            .text_color(rgb(muted()))
                            .truncate()
                            .child(line.reason),
                    )
                    .child(div().flex_1().truncate().child(text.trim_end().to_owned())),
            );
        }

        let fd_report = self
            .caches
            .fd_report
            .get(generation, || fds::build(&self.session.trace));
        rows = rows.child(div().pt_3().text_sm().child("Open file descriptors"));
        if fd_report.table.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("No -y annotations in this trace (capture with strace -y)."),
            );
        } else {
            rows =
                rows.child(div().text_xs().text_color(rgb(muted())).child(
                    "Replayed from the -y annotations; the last known path per descriptor.",
                ));
            for (pid, fds) in fd_report.table.iter().take(6) {
                let exited = fd_report.exited.contains(pid);
                let name = self
                    .session
                    .summary
                    .thread_names
                    .get(pid)
                    .map(|name| format!(" - {name}"))
                    .unwrap_or_default();
                rows = rows.child(div().pt_2().text_xs().text_color(rgb(muted())).child(
                    if exited {
                        format!("thread {pid}{name} (exited, {} left open)", fds.len())
                    } else {
                        format!("thread {pid}{name}")
                    },
                ));
                for (fd, path) in fds.iter().take(15) {
                    rows = rows.child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px_1()
                            .text_xs()
                            .child(
                                div()
                                    .w(px(48.))
                                    .text_right()
                                    .text_color(rgb(muted()))
                                    .child(fd.to_string()),
                            )
                            .child(div().flex_1().truncate().child(path.clone())),
                    );
                }
            }
        }
        if !fd_report.lifetimes.is_empty() {
            rows = rows.child(div().pt_3().text_sm().child("Descriptor lifetimes"));
            for (pid, fd, path, opened, closed) in fd_report.lifetimes.iter().take(10) {
                let status = match closed {
                    Some(closed) => Self::format_dur(Some(closed.saturating_sub(*opened))),
                    None => "still open".to_owned(),
                };
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_1()
                        .text_xs()
                        .child(
                            div()
                                .w(px(48.))
                                .text_right()
                                .text_color(rgb(muted()))
                                .child(fd.to_string()),
                        )
                        .child(div().flex_1().truncate().child(path.clone()))
                        .child(div().text_color(rgb(muted())).child(format!("pid {pid}")))
                        .child(
                            div()
                                .w(px(90.))
                                .text_right()
                                .text_color(rgb(if closed.is_some() { muted() } else { accent() }))
                                .child(status),
                        ),
                );
            }
        }
        if !fd_report.io.is_empty() {
            rows = rows.child(div().pt_3().text_sm().child("File I/O"));
            for (path, read, written) in fd_report.io.iter().take(10) {
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_1()
                        .text_xs()
                        .child(
                            div()
                                .w(px(150.))
                                .text_right()
                                .text_color(rgb(muted()))
                                .child(format!(
                                    "{} in / {} out",
                                    Self::format_bytes(*read),
                                    Self::format_bytes(*written)
                                )),
                        )
                        .child(div().flex_1().truncate().child(path.clone())),
                );
            }
        }
        let net_report = self
            .caches
            .net_report
            .get(generation, || net::build(&self.session.trace));
        if !net_report.connections.is_empty() || !net_report.dns.is_empty() {
            rows = rows.child(div().pt_3().text_sm().child("Network"));
            for connection in net_report.connections.iter().take(10) {
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_1()
                        .text_xs()
                        .child(
                            div()
                                .w(px(56.))
                                .text_color(rgb(muted()))
                                .child(connection.kind),
                        )
                        .child(div().flex_1().truncate().child(connection.peer.clone()))
                        .child(
                            div()
                                .text_color(rgb(muted()))
                                .child(connection.result.clone()),
                        ),
                );
            }
            if !net_report.dns.is_empty() {
                rows = rows.child(
                    div()
                        .px_1()
                        .text_xs()
                        .text_color(rgb(muted()))
                        .child(format!("DNS queries: {}", net_report.dns.join(", "))),
                );
            }
        }
        if !fd_report.repeated.is_empty() {
            rows = rows.child(div().pt_3().text_sm().child("Opened more than once"));
            for (path, count) in &fd_report.repeated {
                rows = rows.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_1()
                        .text_xs()
                        .child(
                            div()
                                .w(px(48.))
                                .text_right()
                                .text_color(rgb(palette().warning))
                                .child(format!("{count}x")),
                        )
                        .child(div().flex_1().truncate().child(path.clone())),
                );
            }
        }
        rows.into_any_element()
    }

    /// Saves the summary (counts, totals, p95 and errors per syscall) as JSON,
    /// or as an HTML table when the chosen file ends in `.html`.
    pub(super) fn export_summary(&mut self, cx: &mut Context<Self>) {
        let stats = &self.session.trace.stats;
        let payload = serde_json::json!({
            "lines": stats.lines,
            "parsed": stats.parsed,
            "unparsed": stats.unparsed,
            "events": self.session.trace.events.len(),
            "syscalls": self.session.summary.syscalls,
            "errors": self.session.summary.errors,
            "by_name": self.session
                .summary
                .by_name
                .iter()
                .map(|agg| {
                    serde_json::json!({
                        "name": agg.name.clone(),
                        "count": agg.count,
                        "total_ns": agg.total_ns,
                        "p95_ns": agg.percentile(0.95),
                        "errors": agg.errors,
                    })
                })
                .collect::<Vec<_>>(),
        });
        let json_text = serde_json::to_string_pretty(&payload).unwrap_or_default();
        let html_text = Self::summary_html(
            &self.session.summary,
            self.session.trace.events.len(),
            self.session.label.as_ref(),
        );
        cx.spawn(async move |this, cx| {
            let mut written = None;
            let mut error = None;
            match SelectedFiles::save_file()
                .title("Export summary")
                .accept_label("Save")
                .current_name("syslumen-summary.json")
                .modal(true)
                .filter(FileFilter::new("JSON").glob("*.json"))
                .filter(FileFilter::new("HTML").glob("*.html"))
                .send()
                .await
            {
                Ok(request) => match request.response() {
                    Ok(files) => {
                        if let Some(uri) = files.uris().first()
                            && let Ok(url) = url::Url::parse(uri.as_str())
                            && let Ok(path) = url.to_file_path()
                        {
                            let html = path
                                .extension()
                                .is_some_and(|extension| extension == "html");
                            let text = if html { &html_text } else { &json_text };
                            match std::fs::write(&path, text) {
                                Ok(()) => written = Some(path),
                                Err(err) => error = Some(format!("Could not write: {err}")),
                            }
                        }
                    }
                    Err(err) => error = Self::portal_error(&err),
                },
                Err(err) => error = Self::portal_error(&err),
            }
            let _ = this.update(cx, |this, cx| {
                if let Some(message) = error {
                    this.set_status(message, cx);
                } else if let Some(path) = written {
                    this.set_status(format!("Exported summary to {}", path.display()), cx);
                }
            });
        })
        .detach();
    }

    /// The summary as a standalone HTML table (for the export dialog).
    fn summary_html(summary: &Summary, events: usize, label: &str) -> String {
        let mut out = String::from(
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Syslumen summary</title></head><body>",
        );
        out.push_str(&format!(
            "<h1>Syslumen summary: {}</h1><p>{} events, {} syscalls, {} errors</p>",
            html_escape(label),
            events,
            summary.syscalls,
            summary.errors
        ));
        out.push_str(
            "<table border=\"1\" cellspacing=\"0\" cellpadding=\"4\"><thead><tr><th>syscall</th><th>calls</th><th>total</th><th>p95</th><th>errors</th></tr></thead><tbody>",
        );
        for agg in &summary.by_name {
            out.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                html_escape(&agg.name),
                agg.count,
                html_escape(&SyslumenApp::format_dur(Some(agg.total_ns))),
                html_escape(&SyslumenApp::format_dur(Some(agg.percentile(0.95)))),
                agg.errors,
            ));
        }
        out.push_str("</tbody></table></body></html>");
        out
    }

    fn process_rows(nodes: &[proctree::ProcessNode], depth: usize) -> Vec<Div> {
        let mut rows = Vec::new();
        for node in nodes {
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_1()
                    .text_xs()
                    .child(
                        div()
                            .w(px(10. * depth as f32))
                            .flex_shrink_0()
                            .child(if depth > 0 { "└" } else { "" }),
                    )
                    .child(
                        div()
                            .w(px(64.))
                            .text_right()
                            .text_color(rgb(muted()))
                            .child(node.pid.to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .child(node.executable.clone().unwrap_or_default()),
                    )
                    .child(div().text_color(rgb(muted())).child({
                        let mut meta = format!(
                            "{} events · {} · {} err",
                            node.events,
                            Self::format_dur(Some(node.total_ns)),
                            node.errors
                        );
                        if node.signals > 0 {
                            meta.push_str(&format!(" · {} signals", node.signals));
                        }
                        if node.exited {
                            meta.push_str(" · exited");
                        }
                        meta
                    })),
            );
            rows.extend(Self::process_rows(&node.children, depth + 1));
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_sort_by_the_chosen_column() {
        let text = "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000010>\n\
                    1 10:00:00.000010 read(3, \"x\", 1) = 1 <0.000002>\n\
                    1 10:00:00.000020 read(3, \"x\", 1) = 1 <0.000002>\n";
        let trace = syslumen::model::parse(text);
        let rows = trace.summary().by_name;
        let by_calls = ordered_rows(&rows, Some((SummaryColumn::Calls, false)));
        assert_eq!(by_calls[0].name, "read", "read has two calls");
        let by_total = ordered_rows(&rows, Some((SummaryColumn::Total, false)));
        assert_eq!(by_total[0].name, "openat", "openat is slower in total");
        let ascending = ordered_rows(&rows, Some((SummaryColumn::Total, true)));
        assert_eq!(ascending[0].name, "read");
        let unsorted = ordered_rows(&rows, None);
        assert_eq!(unsorted.len(), rows.len());
    }

    #[test]
    fn the_summary_html_lists_every_syscall() {
        let trace = syslumen::model::parse(
            "1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000002>\n\
             1 10:00:00.000010 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000004>\n",
        );
        let summary = trace.summary();
        let html = SyslumenApp::summary_html(&summary, trace.events.len(), "demo.log");
        assert!(html.contains("<table"), "has a table");
        assert!(html.contains("read") && html.contains("openat"));
        assert!(html.contains("demo.log"));
    }
}
