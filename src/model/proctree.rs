//! Process tree, inferred from the clone/fork return values.
//!
//! strace -f prints a `clone(...) = <child>` (or fork/vfork) line in the
//! parent thread right before the child's first line, so the return value
//! tells us who spawned whom. Threads appear as separate pids.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::event::{EventKind, Ret, Trace};

/// One process (or thread) and its children.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessNode {
    /// The process (thread) id.
    pub pid: u32,
    /// How many trace lines belong to it.
    pub events: usize,
    /// Sum of the durations of its calls.
    pub total_ns: u64,
    /// Calls that returned an error.
    pub errors: usize,
    /// Signal events delivered to this pid.
    pub signals: usize,
    /// A signal event was also the end of the process.
    pub exited: bool,
    /// The program of its first execve, if any.
    pub executable: Option<String>,
    /// Processes it spawned (or threads it created).
    pub children: Vec<ProcessNode>,
}

/// Builds the forest of processes, one root per pid nobody spawned.
pub fn build(trace: &Trace) -> Vec<ProcessNode> {
    let text = trace.text.as_str();
    let mut events: BTreeMap<u32, usize> = BTreeMap::new();
    let mut executables: HashMap<u32, String> = HashMap::new();
    let mut parents: HashMap<u32, u32> = HashMap::new();
    let mut signals: HashMap<u32, usize> = HashMap::new();
    let mut exits: HashSet<u32> = HashSet::new();
    let mut totals: HashMap<u32, u64> = HashMap::new();
    let mut errors: HashMap<u32, usize> = HashMap::new();
    for event in &trace.events {
        *events.entry(event.pid).or_default() += 1;
        *totals.entry(event.pid).or_default() += event.dur_ns.unwrap_or(0);
        if event.flags.contains(crate::model::EventFlags::ERROR) {
            *errors.entry(event.pid).or_default() += 1;
        }
        match event.kind {
            EventKind::Signal => *signals.entry(event.pid).or_default() += 1,
            EventKind::Exit => {
                exits.insert(event.pid);
            }
            EventKind::Syscall => {}
        }
        let name = event.name.as_str(text);
        if name == "execve"
            && let Some(program) = first_quoted(event.args.as_str(text))
        {
            executables.entry(event.pid).or_insert(program);
        }
        if matches!(name, "clone" | "clone3" | "fork" | "vfork")
            && let Ret::Int(child) = event.ret
            && child > 0
            && child as u64 <= u32::MAX as u64
        {
            parents.entry(child as u32).or_insert(event.pid);
        }
    }

    let pids: Vec<u32> = events.keys().copied().collect();
    let known: BTreeSet<u32> = pids.iter().copied().collect();
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut roots: Vec<u32> = Vec::new();
    for &pid in &pids {
        match parents.get(&pid).filter(|parent| known.contains(parent)) {
            Some(parent) if *parent != pid => children.entry(*parent).or_default().push(pid),
            _ => roots.push(pid),
        }
    }

    struct Facts<'a> {
        events: &'a BTreeMap<u32, usize>,
        executables: &'a HashMap<u32, String>,
        signals: &'a HashMap<u32, usize>,
        exits: &'a HashSet<u32>,
        totals: &'a HashMap<u32, u64>,
        errors: &'a HashMap<u32, usize>,
    }

    fn node(
        pid: u32,
        facts: &Facts<'_>,
        children: &mut HashMap<u32, Vec<u32>>,
        depth: usize,
    ) -> ProcessNode {
        // The depth cap also stops a cyclic parent map from recursing forever.
        let mut kids = if depth < 64 {
            children
                .remove(&pid)
                .unwrap_or_default()
                .into_iter()
                .map(|child| node(child, facts, children, depth + 1))
                .collect()
        } else {
            Vec::new()
        };
        kids.sort_by_key(|kid: &ProcessNode| kid.pid);
        ProcessNode {
            pid,
            events: facts.events.get(&pid).copied().unwrap_or(0),
            total_ns: facts.totals.get(&pid).copied().unwrap_or(0),
            errors: facts.errors.get(&pid).copied().unwrap_or(0),
            signals: facts.signals.get(&pid).copied().unwrap_or(0),
            exited: facts.exits.contains(&pid),
            executable: facts.executables.get(&pid).cloned(),
            children: kids,
        }
    }

    let mut forest: Vec<ProcessNode> = roots
        .into_iter()
        .map(|pid| {
            let facts = Facts {
                events: &events,
                executables: &executables,
                signals: &signals,
                exits: &exits,
                totals: &totals,
                errors: &errors,
            };
            node(pid, &facts, &mut children, 0)
        })
        .collect();
    forest.sort_by_key(|root| root.pid);
    forest
}

/// The first double-quoted string, for `execve("/usr/bin/sh", ...)`.
fn first_quoted(text: &str) -> Option<String> {
    let start = text.find('"')? + 1;
    let end = text[start..].find('"')?;
    Some(text[start..start + end].to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_children_to_their_parent() {
        let text = "\
100 10:00:00.000000 execve(\"/bin/parent\", [\"parent\"], 0x1) = 0 <0.000001>
100 10:00:00.000010 clone(child_stack=NULL, flags=CLONE) = 101 <0.000002>
101 10:00:00.000020 execve(\"/bin/child\", [\"child\"], 0x1) = 0 <0.000001>
101 10:00:00.000030 read(3, \"x\", 1) = 1 <0.000001>
200 10:00:00.000040 execve(\"/bin/other\", [\"other\"], 0x1) = 0 <0.000001>
";
        let trace = crate::model::parse(text);
        let forest = build(&trace);
        assert_eq!(forest.len(), 2);
        assert_eq!(forest[0].pid, 100);
        assert_eq!(forest[0].executable.as_deref(), Some("/bin/parent"));
        assert_eq!(forest[0].children.len(), 1);
        assert_eq!(forest[0].children[0].pid, 101);
        assert_eq!(forest[0].children[0].events, 2);
        assert_eq!(forest[1].pid, 200);
    }

    #[test]
    fn ignores_failed_and_self_parents() {
        let text = "\
1 10:00:00.000000 clone(child_stack=NULL, flags=CLONE) = -1 EINVAL (Invalid argument) <0.000001>
1 10:00:00.000010 clone(child_stack=NULL, flags=CLONE) = 1 <0.000001>
";
        let trace = crate::model::parse(text);
        let forest = build(&trace);
        assert_eq!(forest.len(), 1);
        assert_eq!(forest[0].pid, 1);
        assert!(forest[0].children.is_empty());
    }

    #[test]
    fn counts_signals_and_exits_per_pid() {
        let text = "\
1 10:00:00.000000 read(3, \"x\", 1) = 1 <0.000001>
1 10:00:00.000010 --- SIGCHLD {si_signo=SIGCHLD, si_code=CLD_EXITED} ---
1 10:00:00.000020 +++ exited with 0 +++
";
        let trace = crate::model::parse(text);
        let forest = build(&trace);
        assert_eq!(forest.len(), 1);
        assert_eq!(forest[0].signals, 1, "one signal line");
        assert!(forest[0].exited, "the exit line belongs to the pid");
        assert_eq!(forest[0].total_ns, 1_000, "the read took 1 us");
        assert_eq!(forest[0].errors, 0);
    }
}
