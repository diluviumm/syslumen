//! Flame graph aggregation of the `strace -k` call stacks.
//!
//! Every event that carries a stack contributes its duration to each frame
//! on the path from the outermost frame to the innermost one, so a frame's
//! value is the time spent inside it.

use super::event::Trace;
use super::stack::{StackFrame, parse_stack};

/// The aggregated flame graph: roots, total time and stack count.
#[derive(Default)]
pub struct FlameData {
    /// The root frames (children merged by name, heaviest first).
    pub tree: Vec<FlameNode>,
    /// Sum of the durations of the events that carried a stack.
    pub total_ns: u64,
    /// How many events carried a stack.
    pub stacks: usize,
}

/// One merged frame and the frames it called.
pub struct FlameNode {
    /// The frame's symbol (or its module when there is none).
    pub name: String,
    /// The module (library/binary) the frame came from, when known.
    pub module: Option<String>,
    /// Time spent in this frame and everything below it.
    pub value_ns: u64,
    /// The frames it called.
    pub children: Vec<FlameNode>,
}

/// Aggregates the stacks of every event. Returns the roots, the total time
/// and how many events carried a stack.
pub fn build(trace: &Trace) -> (Vec<FlameNode>, u64, usize) {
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
        let trace = crate::model::parse(text);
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
        let trace = crate::model::parse("1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000002>\n");
        let (roots, total, stacks) = build(&trace);
        assert!(roots.is_empty());
        assert_eq!(total, 0);
        assert_eq!(stacks, 0);
    }
}
