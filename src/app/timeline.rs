use super::*;

impl SyslumenApp {
    pub(super) fn render_timeline(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focusable = !self.modal_open();
        let zoom_out_tip = self.tip("Zoom out and show a wider time range.", cx);
        let zoom_in_tip = self.tip("Zoom in to inspect a narrow time range.", cx);
        let pan_left_tip = self.tip("Move the visible time range to the left.", cx);
        let pan_right_tip = self.tip("Move the visible time range to the right.", cx);
        let reset_tip = self.tip("Reset zoom and pan to the whole trace.", cx);
        let range_tip = self.tip("Show only the events inside the visible time range.", cx);
        let selected = self.ui.selected;
        let geometry = self.ui.timeline_geometry.clone();
        let brush = self.ui.timeline_brush.clone();
        let lanes = self.session.lanes.clone();
        let trace = self.session.trace.clone();
        let hidden = self.ui.hidden_categories.clone();
        let hidden_for_paint = hidden.clone();
        let no_lanes = lanes.is_empty();
        let no_events = trace.events.is_empty();
        let zoom = self.ui.zoom;
        let pan = self.ui.pan;
        let (start, end) = timeline_window(zoom, pan, self.session.t_min, self.session.t_max);
        let window_span = (end - start).max(1.0);
        let hover_readout = match self.ui.hovered {
            Some(index) => {
                let event = &self.session.trace.events[index];
                format!(
                    "{}  {}  {}",
                    Self::format_time(event.t_ns),
                    event.name.as_str(self.session.trace.text.as_str()),
                    Self::format_dur(event.dur_ns)
                )
            }
            None => "hover the timeline to inspect an event".to_owned(),
        };

        let controls = div()
            .flex()
            .items_center()
            .gap_1()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(rgb(border()))
            .child(Self::control_button(
                entity.clone(),
                "zoom-out",
                "-",
                |this| {
                    this.ui.zoom = (this.ui.zoom / 2.0).max(1.0);
                },
                zoom_out_tip.clone(),
                focusable,
            ))
            .child(Self::control_button(
                entity.clone(),
                "zoom-in",
                "+",
                |this| {
                    this.ui.zoom = (this.ui.zoom * 2.0).min(512.0);
                },
                zoom_in_tip.clone(),
                focusable,
            ))
            .child(Self::control_button(
                entity.clone(),
                "pan-left",
                "<",
                |this| {
                    this.ui.pan = (this.ui.pan - 0.25 / this.ui.zoom).max(0.0);
                },
                pan_left_tip.clone(),
                focusable,
            ))
            .child(Self::control_button(
                entity.clone(),
                "pan-right",
                ">",
                |this| {
                    this.ui.pan = (this.ui.pan + 0.25 / this.ui.zoom).min(1.0);
                },
                pan_right_tip.clone(),
                focusable,
            ))
            .child(Self::control_button(
                entity.clone(),
                "zoom-reset",
                "reset",
                |this| {
                    this.ui.zoom = 1.0;
                    this.ui.pan = 0.5;
                },
                reset_tip.clone(),
                focusable,
            ))
            .child(Self::control_button(
                entity.clone(),
                "filter-range",
                "filter to view",
                |this| {
                    let (start, end) = timeline_window(
                        this.ui.zoom,
                        this.ui.pan,
                        this.session.t_min,
                        this.session.t_max,
                    );
                    this.session.time_range = Some((start.max(0.0) as u64, end as u64));
                    this.apply_filter();
                },
                range_tip,
                focusable,
            ))
            .child(
                div()
                    .ml_2()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child(format!(
                        "{} - {}  ({})  |  {} lanes",
                        Self::format_time(start as u64),
                        Self::format_time(end as u64),
                        Self::format_dur(Some(window_span as u64)),
                        lanes.len()
                    )),
            );

        let labels = div()
            .w(px(88.))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .children(lanes.iter().map(|lane| {
                div()
                    .h(px(16.))
                    .flex()
                    .items_center()
                    .px_1()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child(match &lane.name {
                        Some(name) => {
                            format!("{}·{}", name.chars().take(8).collect::<String>(), lane.pid)
                        }
                        None => lane.pid.to_string(),
                    })
            }));

        let chart = div()
            .relative()
            .flex()
            .flex_1()
            .overflow_hidden()
            .child(labels)
            .child(
                div()
                    .flex_1()
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::on_timeline_click))
                    .on_mouse_move(cx.listener(Self::on_timeline_move))
                    .on_mouse_up(MouseButton::Left, cx.listener(Self::on_timeline_mouse_up))
                    .on_scroll(cx.listener(Self::on_timeline_wheel))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, _| {
                                geometry.set((
                                    bounds.origin.x.as_f32(),
                                    bounds.size.width.as_f32(),
                                    start,
                                    end,
                                ));
                                window.paint_quad(fill(bounds, rgb(palette().canvas)));
                                if bounds.size.height <= px(0.) || lanes.is_empty() {
                                    return;
                                }
                                let lane_height = px(16.);
                                let max_lanes =
                                    ((bounds.size.height / lane_height) as f32).max(1.0) as usize;
                                let lane_count = lanes.len().min(max_lanes);

                                for step in 0..=8 {
                                    let x =
                                        bounds.origin.x + bounds.size.width * (step as f32 / 8.0);
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(x, bounds.origin.y),
                                            size(px(1.), bounds.size.height),
                                        ),
                                        rgb(palette().surface),
                                    ));
                                }

                                for (lane_index, lane) in lanes.iter().take(lane_count).enumerate()
                                {
                                    let y = bounds.origin.y + lane_height * lane_index as f32;
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(bounds.origin.x, y),
                                            size(bounds.size.width, lane_height),
                                        ),
                                        rgb(if lane_index.is_multiple_of(2) {
                                            palette().surface
                                        } else {
                                            palette().row_alt
                                        }),
                                    ));
                                    let first = lane.events.partition_point(|&e| {
                                        (trace.events[e as usize].t_ns as f64) < start
                                    });
                                    let last = lane.events.partition_point(|&e| {
                                        (trace.events[e as usize].t_ns as f64) <= end
                                    });
                                    let count = last.saturating_sub(first);
                                    if count == 0 {
                                        continue;
                                    }
                                    let columns = bounds.size.width.as_f32().max(1.0) as usize;
                                    if count > columns * 2 {
                                        // Too many calls to draw one by one: aggregate per
                                        // pixel column so density stays visible at any zoom.
                                        let mut buckets = vec![0u32; columns];
                                        let mut colors = vec![0u32; columns];
                                        for &event_index in &lane.events[first..last] {
                                            let event = &trace.events[event_index as usize];
                                            if hidden_for_paint.contains(Self::category_of(
                                                event.name.as_str(trace.text.as_str()),
                                            )) {
                                                continue;
                                            }
                                            let left = ((event.t_ns as f64 - start) / window_span)
                                                .clamp(0.0, 0.999_999);
                                            let column = (left * columns as f64) as usize;
                                            buckets[column] += 1;
                                            colors[column] = Self::category_color(
                                                event.name.as_str(trace.text.as_str()),
                                            );
                                        }
                                        for (column, &hits) in buckets.iter().enumerate() {
                                            if hits == 0 {
                                                continue;
                                            }
                                            let mut color: Hsla = rgb(colors[column]).into();
                                            color.a = (0.35 + (hits as f32).ln_1p() * 0.2).min(1.0);
                                            window.paint_quad(fill(
                                                Bounds::new(
                                                    point(
                                                        bounds.origin.x + px(column as f32),
                                                        y + px(1.),
                                                    ),
                                                    size(px(1.), lane_height - px(2.)),
                                                ),
                                                color,
                                            ));
                                        }
                                    } else {
                                        let share = (MAX_DRAWN_BLOCKS / lane_count.max(1)).max(1);
                                        let stride = (count / share).max(1);
                                        for &event_index in
                                            lane.events[first..last].iter().step_by(stride)
                                        {
                                            let event = &trace.events[event_index as usize];
                                            if hidden_for_paint.contains(Self::category_of(
                                                event.name.as_str(trace.text.as_str()),
                                            )) {
                                                continue;
                                            }
                                            let left =
                                                ((event.t_ns as f64 - start) / window_span) as f32;
                                            let width = (event.dur_ns.unwrap_or(0) as f64
                                                / window_span)
                                                as f32;
                                            let x = bounds.origin.x + bounds.size.width * left;
                                            let w = (bounds.size.width * width).max(px(3.));
                                            let rect = Bounds::new(
                                                point(x, y + px(1.)),
                                                size(w, lane_height - px(2.)),
                                            );
                                            window.paint_quad(fill(
                                                rect,
                                                rgb(Self::category_color(
                                                    event.name.as_str(trace.text.as_str()),
                                                )),
                                            ));
                                        }
                                    }
                                }
                                if let Some(index) = selected
                                    && let Some(event) = trace.events.get(index)
                                    && (event.t_ns as f64) >= start
                                    && (event.t_ns as f64) <= end
                                {
                                    let left = ((event.t_ns as f64 - start) / window_span) as f32;
                                    let x = bounds.origin.x + bounds.size.width * left;
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(x, bounds.origin.y),
                                            size(px(1.), bounds.size.height),
                                        ),
                                        rgb(palette().warning),
                                    ));
                                }
                                // The brush range being dragged.
                                if let Some((a, b)) = brush.get() {
                                    let left = bounds.origin.x.as_f32();
                                    let right = left + bounds.size.width.as_f32();
                                    let x0 = a.min(b).clamp(left, right);
                                    let x1 = a.max(b).clamp(left, right);
                                    if x1 > x0 {
                                        let mut color: Hsla = rgb(palette().accent).into();
                                        color.a = 0.25;
                                        window.paint_quad(fill(
                                            Bounds::new(
                                                point(px(x0), bounds.origin.y),
                                                size(px(x1 - x0), bounds.size.height),
                                            ),
                                            color,
                                        ));
                                    }
                                }
                            },
                        )
                        .size_full(),
                    ),
            )
            .children(no_lanes.then(|| {
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .text_color(rgb(muted()))
                            .child(if no_events {
                                "Open a trace to see its timeline"
                            } else {
                                "No events in this view"
                            }),
                    )
                    .child(div().text_xs().text_color(rgb(palette().muted_dim)).child(
                        if no_events {
                            "Drop a file on the window, or press o."
                        } else {
                            "Clear the filter or widen the time range."
                        },
                    ))
            }));

        let axis = div()
            .flex()
            .px_3()
            .py_1()
            .text_xs()
            .text_color(rgb(muted()))
            .child(div().w(px(64.)).flex_shrink_0())
            .child(
                div()
                    .flex_1()
                    .flex()
                    .justify_between()
                    .child(Self::format_time(start as u64))
                    .child(Self::format_time(((start + end) / 2.0) as u64))
                    .child(Self::format_time(end as u64)),
            );

        let legend = div()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_1()
            .border_t_1()
            .border_color(rgb(border()))
            .text_xs()
            .text_color(rgb(muted()))
            .child(Self::legend_item(
                entity.clone(),
                focusable,
                palette().accent,
                "file",
                &hidden,
            ))
            .child(Self::legend_item(
                entity.clone(),
                focusable,
                palette().cat_file,
                "I/O",
                &hidden,
            ))
            .child(Self::legend_item(
                entity.clone(),
                focusable,
                palette().cat_mem,
                "memory",
                &hidden,
            ))
            .child(Self::legend_item(
                entity.clone(),
                focusable,
                palette().warning,
                "process",
                &hidden,
            ))
            .child(Self::legend_item(
                entity.clone(),
                focusable,
                palette().cat_lock,
                "sync",
                &hidden,
            ))
            .child(Self::legend_item(
                entity.clone(),
                focusable,
                palette().cat_net,
                "network",
                &hidden,
            ))
            .child(Self::legend_item(
                entity,
                focusable,
                palette().muted_dim,
                "other",
                &hidden,
            ));

        div()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .child(controls)
            .child(
                div()
                    .px_3()
                    .pb_1()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .child(hover_readout),
            )
            .child(chart)
            .child(axis)
            .child(legend)
            .into_any_element()
    }

    fn legend_item(
        entity: Entity<Self>,
        focusable: bool,
        color: u32,
        label: &'static str,
        hidden: &HashSet<&'static str>,
    ) -> impl IntoElement {
        let hidden = hidden.contains(label);
        activate_button(
            div()
                .id(format!("legend-{label}"))
                .flex()
                .items_center()
                .gap_1()
                .rounded_sm()
                .px_1()
                .text_color(rgb(if hidden { palette().muted_dim } else { muted() }))
                .hover(|style| style.bg(rgb(palette().hover))),
            entity,
            focusable,
            move |this, cx| {
                if !this.ui.hidden_categories.remove(label) {
                    this.ui.hidden_categories.insert(label);
                }
                cx.notify();
            },
        )
        .aria_label(if hidden {
            format!("Show {label} events")
        } else {
            format!("Hide {label} events")
        })
        .child(
            div()
                .size_2()
                .rounded_sm()
                .bg(rgb(color))
                .opacity(if hidden { 0.35 } else { 1.0 }),
        )
        .child(label)
    }

    /// Wheel over the timeline zooms around the cursor: the time under the
    /// pointer stays put.
    pub(super) fn on_timeline_wheel(
        &mut self,
        event: &ScrollEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = match event.delta {
            ScrollDelta::Lines(delta) => delta.y,
            ScrollDelta::Pixels(delta) => delta.y.as_f32() / 40.0,
        };
        if delta == 0.0 {
            return;
        }
        let (origin_x, width, _, _) = self.ui.timeline_geometry.get();
        if width <= 0.0 {
            return;
        }
        let cursor = ((event.position.x.as_f32() - origin_x) / width).clamp(0.0, 1.0) as f64;
        let factor = if delta > 0.0 { 1.25 } else { 0.8 };
        let (zoom, pan) = zoom_at(
            self.session.t_min,
            self.session.t_max,
            self.ui.zoom,
            self.ui.pan,
            cursor,
            factor,
        );
        self.ui.zoom = zoom;
        self.ui.pan = pan;
        cx.notify();
    }
}

/// New `(zoom, pan)` after one wheel notch: the zoom is clamped to the
/// supported range and the time under `cursor` (0..1 across the chart) stays
/// under the cursor.
pub(super) fn zoom_at(
    t_min: u64,
    t_max: u64,
    zoom: f64,
    pan: f64,
    cursor: f64,
    factor: f64,
) -> (f64, f64) {
    let (start, end) = timeline_window(zoom, pan, t_min, t_max);
    let (lo, hi) = (t_min as f64, t_max as f64);
    let total = (hi - lo).max(1.0);
    let anchor = start + cursor * (end - start);
    let zoom = (zoom * factor).clamp(1.0, 512.0);
    let visible = (total / zoom).max(1.0);
    // pan is the centre of the window as a fraction of the whole range.
    let pan = ((anchor + visible / 2.0 - cursor * visible - lo) / total).clamp(0.0, 1.0);
    (zoom, pan)
}

/// The time range covered by a brush drag, clamped to the chart and ordered;
/// `None` when the drag is shorter than a few pixels (a click, not a brush).
pub(super) fn brush_range(
    left: f32,
    width: f32,
    start: f64,
    end: f64,
    x0: f32,
    x1: f32,
) -> Option<(u64, u64)> {
    if width <= 0.0 || (x1 - x0).abs() < 3.0 {
        return None;
    }
    let span = (end - start).max(1.0);
    let to_time = |x: f32| start + ((x - left) / width).clamp(0.0, 1.0) as f64 * span;
    let (a, b) = (to_time(x0), to_time(x1));
    Some(((a.min(b)).max(0.0) as u64, (a.max(b)).max(0.0) as u64))
}
