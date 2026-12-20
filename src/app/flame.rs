//! Flame graph of the `strace -k` call stacks.
//!
//! Every event that carries a stack contributes its duration to each frame on
//! the path from the outermost frame to the innermost one, so a frame's width
//! is the time spent inside it. Traces without `-k` stacks have nothing to
//! draw and get an explanatory empty state.

use super::*;
use syslumen::model::{StackFrame, parse_stack};

/// Everything the Flame tab shows.
#[derive(Default)]
pub(super) struct FlameData {
    pub tree: Vec<FlameNode>,
    pub total_ns: u64,
    pub stacks: usize,
}

/// One merged frame and the frames it called.
pub(super) struct FlameNode {
    pub name: String,
    /// The module (library/binary) the frame came from, when known.
    pub module: Option<String>,
    pub value_ns: u64,
    pub children: Vec<FlameNode>,
}

/// Rows of the graph: one per stack depth.
const ROW_HEIGHT: f32 = 18.0;
/// Bounds so a pathological stack cannot build a huge element tree.
const MAX_DEPTH: usize = 32;
const MAX_PER_ROW: usize = 400;

/// Aggregates the stacks of every event. Returns the roots, the total time and
/// how many events carried a stack.
pub(super) fn build(trace: &Trace) -> (Vec<FlameNode>, u64, usize) {
    let text = trace.text.as_str();
    let mut roots: Vec<FlameNode> = Vec::new();
    let mut total = 0u64;
    let mut stacks = 0usize;
    for event in &trace.events {
        let Some(duration) = event.dur_ns else {
            continue;
        };
        if duration == 0 {
            continue;
        }
        let frames: Vec<StackFrame> = parse_stack(text, event.raw);
        if frames.is_empty() {
            continue;
        }
        stacks += 1;
        total = total.saturating_add(duration);
        // The stack is printed innermost first; the graph is rooted at the
        // outermost frame.
        let names: Vec<(&str, &str)> = frames
            .iter()
            .rev()
            .map(|frame| {
                let symbol = frame.symbol.as_str(text);
                let module = frame.module.as_str(text);
                if symbol.is_empty() {
                    (module, module)
                } else {
                    (symbol, module)
                }
            })
            .collect();
        insert(&mut roots, &names, duration);
    }
    sort(&mut roots);
    (roots, total, stacks)
}

fn insert(nodes: &mut Vec<FlameNode>, names: &[(&str, &str)], duration: u64) {
    let Some(((head, module), rest)) = names.split_first() else {
        return;
    };
    let position = match nodes.iter().position(|node| node.name == *head) {
        Some(position) => position,
        None => {
            nodes.push(FlameNode {
                name: (*head).to_owned(),
                module: (!module.is_empty()).then(|| (*module).to_owned()),
                value_ns: 0,
                children: Vec::new(),
            });
            nodes.len() - 1
        }
    };
    let node = &mut nodes[position];
    node.value_ns = node.value_ns.saturating_add(duration);
    if node.module.is_none() && !module.is_empty() {
        node.module = Some((*module).to_owned());
    }
    insert(&mut node.children, rest, duration);
}

fn sort(nodes: &mut [FlameNode]) {
    for node in nodes.iter_mut() {
        sort(&mut node.children);
    }
    nodes.sort_by(|a, b| {
        b.value_ns
            .cmp(&a.value_ns)
            .then_with(|| a.name.cmp(&b.name))
    });
}

/// Collects one row per depth in left-to-right order, with the index path
/// from the root for every frame (so a frame can be zoomed into).
fn collect<'a>(
    nodes: &'a [FlameNode],
    depth: usize,
    path: &mut Vec<usize>,
    rows: &mut Vec<Vec<(Vec<usize>, &'a FlameNode)>>,
) {
    if nodes.is_empty() || depth >= MAX_DEPTH {
        return;
    }
    if rows.len() <= depth {
        rows.push(Vec::new());
    }
    for (index, node) in nodes.iter().enumerate() {
        path.push(index);
        rows[depth].push((path.clone(), node));
        collect(&node.children, depth + 1, path, rows);
        path.pop();
    }
}

/// Walks down `path` and returns the subtree root.
fn resolve<'a>(nodes: &'a [FlameNode], path: &[usize]) -> Option<&'a FlameNode> {
    let (first, rest) = path.split_first()?;
    let node = nodes.get(*first)?;
    if rest.is_empty() {
        Some(node)
    } else {
        resolve(&node.children, rest)
    }
}

impl SyslumenApp {
    pub(super) fn render_flame(
        &mut self,
        entity: Entity<Self>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let generation = self.trace_generation;
        if self.flame.ready(&generation).is_none() && !self.flame.is_pending() {
            self.flame = cache::Derived::Pending;
            let trace = self.trace.clone();
            cx.spawn(async move |this, cx| {
                let data = cx
                    .background_executor()
                    .spawn(async move {
                        let (tree, total_ns, stacks) = build(&trace);
                        FlameData {
                            tree,
                            total_ns,
                            stacks,
                        }
                    })
                    .await;
                this.update(cx, |this, cx| {
                    this.flame.set(generation, data);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
        let Some(data) = self.flame.ready(&generation) else {
            return div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_xs()
                .text_color(rgb(muted()))
                .child("Computing the flame graph...")
                .into_any_element();
        };

        if data.total_ns == 0 {
            let (title, hint) = if self.trace.events.is_empty() {
                (
                    "Open a trace to see its flame graph",
                    "Drop a file on the window, or press o.",
                )
            } else {
                (
                    "No call stacks in this trace",
                    "Capture with strace -k to record stacks for every syscall.",
                )
            };
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_1()
                .child(div().text_sm().text_color(rgb(muted())).child(title))
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette().muted_dim))
                        .child(hint),
                )
                .into_any_element();
        }

        let mut rows: Vec<Vec<(Vec<usize>, &FlameNode)>> = Vec::new();
        let zoom = self.flame_zoom.clone();
        let zoomed_root = zoom.as_deref().and_then(|path| resolve(&data.tree, path));
        let root_slice: &[FlameNode] = match zoomed_root {
            Some(node) => std::slice::from_ref(node),
            None => &data.tree,
        };
        collect(root_slice, 0, &mut Vec::new(), &mut rows);
        let query = self.query.to_ascii_lowercase();
        let inverted = self.flame_inverted;
        let by_module = self.flame_color_by_module;
        if inverted {
            // The root ends up at the bottom, like a classic flame graph.
            rows.reverse();
        }
        let depth = rows.len();
        let hovered = self.hovered_flame.and_then(|(level, position)| {
            rows.get(level)
                .and_then(|row| row.get(position))
                .map(|(_, node)| *node)
        });
        let header = match hovered {
            Some(node) => frame_readout(node, data.total_ns),
            None => format!(
                "{} stacks, {} total",
                data.stacks,
                Self::format_dur(Some(data.total_ns))
            ),
        };

        div()
            .id("flame")
            .flex()
            .flex_col()
            .flex_1()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .text_color(rgb(muted()))
                    .border_b_1()
                    .border_color(rgb(border()))
                    .child(header)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(format!("{depth} levels - width is time"))
                            .child({
                                activate_button(
                                    div()
                                        .id("flame-invert")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(if inverted {
                                            accent()
                                        } else {
                                            border()
                                        }))
                                        .text_color(rgb(if inverted { accent() } else { muted() }))
                                        .hover(|style| style.bg(rgb(palette().hover))),
                                    entity.clone(),
                                    true,
                                    |this, cx| {
                                        this.flame_inverted = !this.flame_inverted;
                                        cx.notify();
                                    },
                                )
                                .aria_label("Flip the flame graph (icicle)")
                                .child(if inverted {
                                    "icicle: on"
                                } else {
                                    "icicle"
                                })
                            })
                            .child({
                                activate_button(
                                    div()
                                        .id("flame-color")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(if by_module {
                                            accent()
                                        } else {
                                            border()
                                        }))
                                        .text_color(rgb(if by_module { accent() } else { muted() }))
                                        .hover(|style| style.bg(rgb(palette().hover))),
                                    entity.clone(),
                                    true,
                                    |this, cx| {
                                        this.flame_color_by_module = !this.flame_color_by_module;
                                        cx.notify();
                                    },
                                )
                                .aria_label("Colour frames by module")
                                .child(if by_module {
                                    "colour: module"
                                } else {
                                    "colour: depth"
                                })
                            })
                            .children(zoom.is_some().then(|| {
                                activate_button(
                                    div()
                                        .id("flame-reset")
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(rgb(border()))
                                        .hover(|style| style.bg(rgb(palette().hover))),
                                    entity.clone(),
                                    true,
                                    |this, cx| {
                                        this.flame_zoom = None;
                                        cx.notify();
                                    },
                                )
                                .aria_label("Zoom out to the whole flame graph")
                                .child("reset zoom")
                            })),
                    ),
            )
            .child(
                div()
                    .id("flame-rows")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .overflow_y_scroll()
                    .children(rows.iter().enumerate().map(|(level, row)| {
                        div().flex().h(px(ROW_HEIGHT)).w_full().children(
                            row.iter()
                                .filter(|(_, node)| {
                                    query.is_empty() || contains_ci(&node.name, &query)
                                })
                                .take(MAX_PER_ROW)
                                .enumerate()
                                .map(|(position, (path, node))| {
                                    let click_entity = entity.clone();
                                    let hover_entity = entity.clone();
                                    let zoom_path = path.clone();
                                    let color = if by_module {
                                        module_color(node.module.as_deref())
                                    } else {
                                        FLAME_COLORS[level % FLAME_COLORS.len()]
                                    };
                                    div()
                                        .id(format!("flame-{level}-{position}"))
                                        .flex_grow(node.value_ns as f32)
                                        .min_w(px(2.))
                                        .h_full()
                                        .overflow_hidden()
                                        .bg(rgb(color))
                                        .border_r_1()
                                        .border_color(rgb(bg()))
                                        .px_1()
                                        .text_xs()
                                        .text_color(rgb(0x0e1116))
                                        .on_click(move |_, _, cx| {
                                            let zoom_path = zoom_path.clone();
                                            click_entity.update(cx, |this, cx| {
                                                this.flame_zoom = Some(zoom_path);
                                                this.hovered_flame = None;
                                                cx.notify();
                                            });
                                        })
                                        .on_hover(move |hovered, _, cx| {
                                            hover_entity.update(cx, |this, cx| {
                                                if *hovered {
                                                    this.hovered_flame = Some((level, position));
                                                    cx.notify();
                                                } else if this.hovered_flame
                                                    == Some((level, position))
                                                {
                                                    this.hovered_flame = None;
                                                    cx.notify();
                                                }
                                            });
                                        })
                                        .child(node.name.clone())
                                }),
                        )
                    })),
            )
            .into_any_element()
    }
}

/// Frame colours by depth, bright enough for dark text on top.
const FLAME_COLORS: &[u32] = &[
    0x36c692, 0x4aa8ff, 0xb18cff, 0xffb454, 0x5ad1d1, 0xff9bd1, 0xa3e635, 0xf97316,
];

/// A stable colour per module, so the frames of one library share it.
fn module_color(module: Option<&str>) -> u32 {
    let Some(module) = module else {
        return FLAME_COLORS[0];
    };
    let mut hash = 0usize;
    for byte in module.bytes() {
        hash = hash.wrapping_mul(31).wrapping_add(byte as usize);
    }
    FLAME_COLORS[hash % FLAME_COLORS.len()]
}

/// The hover readout for one frame: name, module, time and share.
fn frame_readout(node: &FlameNode, total_ns: u64) -> String {
    let share = if total_ns == 0 {
        0.0
    } else {
        100.0 * node.value_ns as f64 / total_ns as f64
    };
    format!(
        "{} · {} · {} · {share:.1}%",
        node.name,
        node.module.as_deref().unwrap_or("?"),
        SyslumenApp::format_dur(Some(node.value_ns)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_shared_frames_and_sums_time() {
        let text = "\
1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000004>
 > /lib/libc.so.6(open64+0x3b) [0x7f1]
 > /bin/cat(main+0x1a) [0x5501]
1 10:00:00.000010 read(3, \"x\", 1) = 1 <0.000002>
 > /lib/libc.so.6(read+0x10) [0x7f2]
 > /bin/cat(main+0x1a) [0x5501]
";
        let trace = syslumen::model::parse(text);
        let (roots, total, stacks) = build(&trace);
        assert_eq!(stacks, 2);
        assert_eq!(total, 6_000);
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].name, "main");
        assert_eq!(roots[0].value_ns, 6_000);
        assert_eq!(roots[0].children.len(), 2);
        let open = &roots[0].children[0];
        assert_eq!(open.name, "open64");
        assert_eq!(open.value_ns, 4_000);
    }

    #[test]
    fn ignores_events_without_stacks() {
        let trace = syslumen::model::parse("1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000002>\n");
        let (roots, total, stacks) = build(&trace);
        assert!(roots.is_empty());
        assert_eq!(total, 0);
        assert_eq!(stacks, 0);
    }

    #[test]
    fn module_colours_are_stable_per_module() {
        assert_eq!(
            module_color(Some("/bin/cat")),
            module_color(Some("/bin/cat"))
        );
        assert_eq!(module_color(None), FLAME_COLORS[0]);
    }

    #[test]
    fn paths_resolve_back_to_the_frames() {
        let text = "1 10:00:00.000000 openat(AT_FDCWD, \"/a\", O_RDONLY) = 3 <0.000004>\n > /lib/libc.so.6(open64+0x3b) [0x7f1]\n > /bin/cat(main+0x1a) [0x5501]\n1 10:00:00.000010 read(3, \"x\", 1) = 1 <0.000002>\n > /lib/libc.so.6(read+0x10) [0x7f2]\n > /bin/cat(main+0x1a) [0x5501]\n";
        let trace = syslumen::model::parse(text);
        let (roots, _, _) = build(&trace);
        let mut rows = Vec::new();
        collect(&roots, 0, &mut Vec::new(), &mut rows);
        assert_eq!(rows[0][0].0, vec![0], "the root frame's path");
        assert_eq!(rows[1][0].0, vec![0, 0], "its first child");
        let node = resolve(&roots, &[0, 0]).expect("path resolves");
        assert_eq!(node.name, rows[1][0].1.name);
        assert!(resolve(&roots, &[99]).is_none());
    }

    #[test]
    fn the_readout_names_the_frame_module_time_and_share() {
        let text = "1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000004>\n > /lib/libc.so.6(read+0x10) [0x7f2]\n > /bin/cat(main+0x1a) [0x5501]\n";
        let trace = syslumen::model::parse(text);
        let (roots, total, _) = build(&trace);
        let readout = frame_readout(&roots[0], total);
        assert!(readout.contains("main"), "{readout}");
        assert!(readout.contains("/bin/cat"), "{readout}");
        assert!(readout.contains("100.0%"), "{readout}");
    }
}
