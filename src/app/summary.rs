use super::*;

impl SyslumenApp {
    pub(super) fn render_summary(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.summary.by_name.is_empty() {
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
            .summary
            .by_name
            .iter()
            .map(|a| a.count)
            .max()
            .unwrap_or(1)
            .max(1) as f32;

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
                        ),
                )
                .child(
                    div().text_xs().text_color(rgb(muted())).child(
                        "Time is the sum of the syscall durations, p95 is approximate (log2 buckets). Errors are calls that returned -1.",
                    ),
                ),
        );
        rows = rows.child(div().pt_3().text_sm().child("Slowest calls"));
        if self.slowest.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("No durations recorded."),
            );
        }
        for &index in &self.slowest {
            let event = &self.trace.events[index as usize];
            let text = self.trace.text.as_str();
            let name = event.name.as_str(text).to_owned();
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
                    !self.modal_open(),
                    move |this, _cx| {
                        this.selected = Some(index as usize);
                        this.tab = Tab::Events;
                    },
                )
                .focus(|style| style.bg(rgb(palette().hover)))
                .aria_label(format!("Open event {index} in the table"))
                .child(div().w(px(80.)).text_color(rgb(muted())).child(when))
                .child(div().w(px(140.)).truncate().child(name))
                .child(
                    div()
                        .w(px(80.))
                        .text_right()
                        .text_color(rgb(accent()))
                        .child(duration),
                ),
            );
        }
        rows = rows.child(div().pt_3().text_sm().child("Errors by errno"));
        if self.errno_counts.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child("No failed calls."),
            );
        }
        for (position, (name, count)) in self.errno_counts.iter().enumerate() {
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
                        this.query = query.clone();
                        this.apply_filter();
                        this.tab = Tab::Events;
                    },
                )
                .focus(|style| style.bg(rgb(palette().hover)))
                .aria_label(format!("Filter by errno {name}"))
                .child(div().w(px(140.)).child(name.clone()))
                .child(div().text_color(rgb(error_text())).child(count.to_string())),
            );
        }
        rows = rows.child(
            div()
                .flex()
                .gap_2()
                .text_xs()
                .text_color(rgb(muted()))
                .pb_1()
                .child(div().w(px(140.)).child("syscall"))
                .child(div().w(px(180.)).child("share"))
                .child(div().w(px(60.)).text_right().child("calls"))
                .child(div().w(px(80.)).text_right().child("total time"))
                .child(div().w(px(70.)).text_right().child("p95"))
                .child(div().w(px(50.)).text_right().child("errors")),
        );
        for (index, agg) in self.summary.by_name.iter().take(40).enumerate() {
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
                        this.query = name.clone();
                        this.apply_filter();
                        this.tab = Tab::Events;
                    },
                )
                .focus(|style| style.bg(rgb(palette().hover)))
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
        let generation = self.trace_generation;
        let process_tree = self
            .process_tree
            .get(generation, || proctree::build(&self.trace));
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

        let exec_times = self
            .exec_times
            .get(generation, || trace_ops::time_per_executable(&self.trace));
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

        rows = rows.child(
            div()
                .pt_3()
                .text_sm()
                .child(format!("Unparsed lines ({})", self.trace.stats.unparsed)),
        );
        if self.trace.unparsed_lines.is_empty() {
            rows = rows.child(div().text_xs().text_color(rgb(muted())).child(
                if self.trace.stats.unparsed > 0 {
                    "Too many to record individually."
                } else {
                    "Every line was parsed."
                },
            ));
        }
        for line in self.trace.unparsed_lines.iter().take(100) {
            let text = line.raw.as_str(self.trace.text.as_str());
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

        let fd_report = self.fd_report.get(generation, || fds::build(&self.trace));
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
                rows = rows.child(div().pt_2().text_xs().text_color(rgb(muted())).child(
                    if exited {
                        format!("thread {pid} (exited, {} left open)", fds.len())
                    } else {
                        format!("thread {pid}")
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

    /// Saves the summary (counts, totals, p95 and errors per syscall) as JSON.
    pub(super) fn export_summary(&mut self, cx: &mut Context<Self>) {
        let stats = &self.trace.stats;
        let payload = serde_json::json!({
            "lines": stats.lines,
            "parsed": stats.parsed,
            "unparsed": stats.unparsed,
            "events": self.trace.events.len(),
            "syscalls": self.summary.syscalls,
            "errors": self.summary.errors,
            "by_name": self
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
        let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
        cx.spawn(async move |this, cx| {
            let mut written = None;
            let mut error = None;
            match SelectedFiles::save_file()
                .title("Export summary")
                .accept_label("Save")
                .current_name("syslumen-summary.json")
                .modal(true)
                .filter(FileFilter::new("JSON").glob("*.json"))
                .send()
                .await
            {
                Ok(request) => match request.response() {
                    Ok(files) => {
                        if let Some(uri) = files.uris().first()
                            && let Ok(url) = url::Url::parse(uri.as_str())
                            && let Ok(path) = url.to_file_path()
                        {
                            match std::fs::write(&path, &text) {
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
                    .child(
                        div()
                            .text_color(rgb(muted()))
                            .child(format!("{} events", node.events)),
                    ),
            );
            rows.extend(Self::process_rows(&node.children, depth + 1));
        }
        rows
    }
}
