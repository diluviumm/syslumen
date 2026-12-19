use super::*;

/// One parsed filter query, compiled once per filter change.
pub(super) struct QueryMatcher {
    terms: Vec<QueryTerm>,
}

pub(super) struct QueryTerm {
    negate: bool,
    kind: QueryKind,
}

pub(super) enum QueryKind {
    Text(String),
    Field(String, String),
    Regex(regex::Regex),
}

impl QueryMatcher {
    /// Splits terms by spaces. A term is `re:<pattern>`, `field:value`, a plain
    /// substring, or any of those negated with a leading `-`.
    pub(super) fn new(query: &str) -> Self {
        let terms = query
            .split_whitespace()
            .filter_map(|raw| {
                let (negate, term) = match raw.strip_prefix('-') {
                    Some(rest) => (true, rest),
                    None => (false, raw),
                };
                if term.is_empty() {
                    return None;
                }
                let kind = if let Some(pattern) = term.strip_prefix("re:") {
                    match regex::Regex::new(pattern) {
                        Ok(regex) => QueryKind::Regex(regex),
                        Err(_) => QueryKind::Text(term.to_owned()),
                    }
                } else if let Some((key, value)) = term.split_once(':') {
                    QueryKind::Field(key.to_owned(), value.to_owned())
                } else {
                    QueryKind::Text(term.to_owned())
                };
                Some(QueryTerm { negate, kind })
            })
            .collect();
        Self { terms }
    }

    pub(super) fn matches(&self, event: &Event, text: &str) -> bool {
        self.terms.iter().all(|term| term.matches(event, text))
    }
}

impl QueryTerm {
    pub(super) fn matches(&self, event: &Event, text: &str) -> bool {
        let matched = match &self.kind {
            QueryKind::Text(value) => {
                contains_ci(event.name.as_str(text), value)
                    || contains_ci(event.args.as_str(text), value)
                    || value.parse::<u32>().is_ok_and(|pid| pid == event.pid)
            }
            QueryKind::Field(key, value) => match key.as_str() {
                "pid" | "tid" | "thread" => event.pid.to_string().contains(value.as_str()),
                "syscall" | "name" => contains_ci(event.name.as_str(text), value),
                "path" | "arg" | "args" => contains_ci(event.args.as_str(text), value),
                "errno" | "error" => contains_ci(&SyslumenApp::ret_text(event, text), value),
                _ => {
                    contains_ci(event.name.as_str(text), key)
                        || contains_ci(event.args.as_str(text), key)
                }
            },
            QueryKind::Regex(regex) => {
                regex.is_match(event.name.as_str(text)) || regex.is_match(event.args.as_str(text))
            }
        };
        matched != self.negate
    }
}

pub(super) fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
    if needle_lower.is_empty() {
        return true;
    }
    let needle = needle_lower.as_bytes();
    let hay = haystack.as_bytes();
    hay.windows(needle.len()).any(|window| {
        window
            .iter()
            .zip(needle)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
    })
}
