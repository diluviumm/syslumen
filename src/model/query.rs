//! The filter query language: boolean expressions over trace events.

use super::event::Event;
use super::export::{format_time, ret_text};

/// One parsed filter query, compiled once per filter change.
///
/// Grammar, keywords case-insensitive:
///
/// ```text
/// expr  := or
/// or    := and (('or' | '|') and)*
/// and   := unary (('and' | '&')? unary)*      -- juxtaposition means AND
/// unary := '-' unary | 'not' unary | '(' expr ')' | term
/// ```
///
/// A term is `re:<pattern>`, `field:value`, `field<op>value` (op `>`, `<`,
/// `>=`, `<=`, `=` on a numeric field: `duration` in microseconds, `pid`,
/// `tid`, `line`), a plain substring, or any of those negated with a leading
/// `-`.
pub struct QueryMatcher {
    root: QueryNode,
}

enum QueryNode {
    Term(QueryTerm),
    Not(Box<QueryNode>),
    And(Vec<QueryNode>),
    Or(Vec<QueryNode>),
}

struct QueryTerm {
    negate: bool,
    kind: QueryKind,
}

enum QueryKind {
    Text(String),
    Field(String, String),
    Compare(String, CmpOp, String),
    Regex(regex::Regex),
}

#[derive(Clone, Copy)]
enum CmpOp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
}

#[derive(PartialEq)]
enum Token {
    LParen,
    RParen,
    Word(String),
}

/// Fields that accept `key<op>number`; the rest fall back to plain text.
const NUMERIC_FIELDS: [&str; 6] = ["duration", "dur", "pid", "tid", "thread", "line"];

/// Fields that accept `key=value` as a shorthand for `key:value`.
const TEXT_FIELDS: [&str; 14] = [
    "pid", "tid", "thread", "syscall", "name", "path", "arg", "args", "errno", "error", "cat",
    "category", "time", "fd",
];

fn tokenize(query: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut word = String::new();
    for ch in query.chars() {
        match ch {
            '(' | ')' => {
                // Parentheses inside a regex are part of the pattern, not
                // grouping.
                if word.starts_with("re:") || word.starts_with("-re:") {
                    word.push(ch);
                    continue;
                }
                if !word.is_empty() {
                    tokens.push(Token::Word(std::mem::take(&mut word)));
                }
                tokens.push(if ch == '(' {
                    Token::LParen
                } else {
                    Token::RParen
                });
            }
            ch if ch.is_whitespace() => {
                if !word.is_empty() {
                    tokens.push(Token::Word(std::mem::take(&mut word)));
                }
            }
            ch => word.push(ch),
        }
    }
    if !word.is_empty() {
        tokens.push(Token::Word(word));
    }
    tokens
}

fn is_or(token: &Token) -> bool {
    matches!(token, Token::Word(word) if word.eq_ignore_ascii_case("or") || word == "|")
}

fn is_and(token: &Token) -> bool {
    matches!(token, Token::Word(word) if word.eq_ignore_ascii_case("and") || word == "&")
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn advance(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).map(|token| match token {
            Token::LParen => Token::LParen,
            Token::RParen => Token::RParen,
            Token::Word(word) => Token::Word(word.clone()),
        });
        if token.is_some() {
            self.pos += 1;
        }
        token
    }

    fn parse_or(&mut self) -> QueryNode {
        let mut nodes = vec![self.parse_and()];
        while self.peek().is_some_and(is_or) {
            self.pos += 1;
            nodes.push(self.parse_and());
        }
        if nodes.len() == 1 {
            nodes.pop().expect("one node")
        } else {
            QueryNode::Or(nodes)
        }
    }

    fn parse_and(&mut self) -> QueryNode {
        let mut nodes = Vec::new();
        loop {
            match self.peek() {
                None | Some(Token::RParen) => break,
                Some(token) if is_or(token) => break,
                Some(token) if is_and(token) => {
                    self.pos += 1;
                    continue;
                }
                _ => {}
            }
            nodes.push(self.parse_unary());
        }
        match nodes.len() {
            1 => nodes.pop().expect("one node"),
            _ => QueryNode::And(nodes),
        }
    }

    fn parse_unary(&mut self) -> QueryNode {
        match self.advance() {
            Some(Token::LParen) => {
                let node = self.parse_or();
                if self.peek() == Some(&Token::RParen) {
                    self.pos += 1;
                }
                node
            }
            // A stray closing paren or a dangling operator matches everything,
            // like an empty query: filters never abort on a half-typed query.
            Some(Token::RParen) | None => QueryNode::And(Vec::new()),
            Some(Token::Word(word)) => {
                if word == "-" || word.eq_ignore_ascii_case("not") {
                    return QueryNode::Not(Box::new(self.parse_unary()));
                }
                if let Some(rest) = word.strip_prefix('-') {
                    if rest.is_empty() {
                        return QueryNode::Not(Box::new(self.parse_unary()));
                    }
                    return QueryNode::Term(term_from_word(rest, true));
                }
                QueryNode::Term(term_from_word(&word, false))
            }
        }
    }
}

fn term_from_word(term: &str, negate: bool) -> QueryTerm {
    let kind = if let Some(pattern) = term.strip_prefix("re:") {
        match regex::Regex::new(pattern) {
            Ok(regex) => QueryKind::Regex(regex),
            Err(_) => QueryKind::Text(term.to_owned()),
        }
    } else if let Some((key, op, value)) = split_compare(term) {
        QueryKind::Compare(key.to_owned(), op, value.to_owned())
    } else if let Some((key, value)) = term.split_once('=') {
        if TEXT_FIELDS.contains(&key) && !value.is_empty() {
            QueryKind::Field(key.to_owned(), value.to_owned())
        } else {
            QueryKind::Text(term.to_owned())
        }
    } else if let Some((key, value)) = term.split_once(':') {
        QueryKind::Field(key.to_owned(), value.to_owned())
    } else {
        QueryKind::Text(term.to_owned())
    };
    QueryTerm { negate, kind }
}

/// Splits `duration>1000` into key, operator and value, but only for the
/// fields where a numeric comparison means something; everything else stays
/// plain text so `path=/etc` keeps working as a substring search.
fn split_compare(term: &str) -> Option<(&str, CmpOp, &str)> {
    for (pattern, op) in [
        (">=", CmpOp::Ge),
        ("<=", CmpOp::Le),
        (">", CmpOp::Gt),
        ("<", CmpOp::Lt),
        ("=", CmpOp::Eq),
    ] {
        if let Some((key, value)) = term.split_once(pattern)
            && NUMERIC_FIELDS.contains(&key)
            && !value.is_empty()
        {
            return Some((key, op, value));
        }
    }
    None
}

impl QueryMatcher {
    /// Compiles a query once; an empty query matches everything.
    ///
    /// `or`/`|` joins groups, juxtaposition (or `and`/`&`) means AND,
    /// `not`/`-` negates and parentheses group. A term is `re:<pattern>`,
    /// `field:value`, `field<op>value` on a numeric field, or a plain
    /// substring.
    pub fn new(query: &str) -> Self {
        let mut parser = Parser {
            tokens: tokenize(query),
            pos: 0,
        };
        let root = parser.parse_or();
        Self { root }
    }

    /// True when the event matches the whole query.
    pub fn matches(&self, event: &Event, text: &str) -> bool {
        self.root.matches(event, text)
    }
}

impl QueryNode {
    fn matches(&self, event: &Event, text: &str) -> bool {
        match self {
            Self::Term(term) => term.matches(event, text),
            Self::Not(node) => !node.matches(event, text),
            Self::And(nodes) => nodes.iter().all(|node| node.matches(event, text)),
            Self::Or(nodes) => nodes.iter().any(|node| node.matches(event, text)),
        }
    }
}

impl QueryTerm {
    fn matches(&self, event: &Event, text: &str) -> bool {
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
                "errno" | "error" => contains_ci(&ret_text(event, text), value),
                "cat" | "category" => {
                    contains_ci(super::category::of(event.name.as_str(text)).as_str(), value)
                }
                // The clock time as shown in the table ("16:50"), so a minute
                // or an hour can be selected without brushing the timeline.
                "time" => contains_ci(&format_time(event.t_ns), value),
                // The descriptor an event names first, by the same rule as
                // the fd jump (`[` / `]`): the -y annotation, else the fd
                // argument, else the returned descriptor of an open.
                "fd" => {
                    super::fds::event_fd(event, text).is_some_and(|fd| fd.to_string() == *value)
                }
                _ => {
                    contains_ci(event.name.as_str(text), key)
                        || contains_ci(event.args.as_str(text), key)
                }
            },
            QueryKind::Compare(key, op, value) => compare(event, key, *op, value),
            QueryKind::Regex(regex) => {
                regex.is_match(event.name.as_str(text)) || regex.is_match(event.args.as_str(text))
            }
        };
        matched != self.negate
    }
}

/// The numeric value of an event field, for `key<op>number` filters.
fn numeric(event: &Event, key: &str) -> Option<f64> {
    match key {
        // Microseconds, the unit strace -T prints.
        "duration" | "dur" => event.dur_ns.map(|ns| ns as f64 / 1000.0),
        "pid" | "tid" | "thread" => Some(event.pid as f64),
        "line" => Some(event.line_no as f64),
        _ => None,
    }
}

fn compare(event: &Event, key: &str, op: CmpOp, value: &str) -> bool {
    let Some(left) = numeric(event, key) else {
        return false;
    };
    let Ok(right) = value.parse::<f64>() else {
        return false;
    };
    match op {
        CmpOp::Lt => left < right,
        CmpOp::Le => left <= right,
        CmpOp::Gt => left > right,
        CmpOp::Ge => left >= right,
        CmpOp::Eq => (left - right).abs() < f64::EPSILON,
    }
}

/// ASCII case-insensitive substring search; `needle_lower` must already be
/// lowercase, and an empty needle matches everything.
pub fn contains_ci(haystack: &str, needle_lower: &str) -> bool {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_field_matches_the_syscall_family() {
        let trace = crate::model::parse(
            "1 10:00:00.000000 read(3, \"x\", 1) = 1\n\
             1 10:00:00.000010 socket(AF_INET, SOCK_STREAM, 0) = 3\n\
             1 10:00:00.000020 openat(AT_FDCWD, \"/a\", O_RDONLY) = 4\n\
             1 10:00:00.000030 futex(0x1, FUTEX_WAIT, 0) = 0\n",
        );
        let text = trace.text.as_str();
        let names = |query: &str| -> Vec<String> {
            let matcher = QueryMatcher::new(query);
            trace
                .events
                .iter()
                .filter(|event| matcher.matches(event, text))
                .map(|event| event.name.as_str(text).to_owned())
                .collect()
        };
        assert_eq!(names("cat:network"), vec!["socket"]);
        assert_eq!(names("category=io"), vec!["read"]);
        assert_eq!(names("cat:sync"), vec!["futex"]);
        assert_eq!(names("-cat:file"), vec!["read", "socket", "futex"]);
        // `time:` matches the clock time as displayed ("10:00").
        assert_eq!(names("time:10:00").len(), 4);
        assert!(names("time:23:59").is_empty());
    }

    #[test]
    fn fd_field_matches_the_descriptor_an_event_names() {
        let trace = crate::model::parse(
            "1 10:00:00.000000 read(3, \"x\", 1) = 1\n\
             1 10:00:00.000010 socket(AF_INET, SOCK_STREAM, 0) = 5\n\
             1 10:00:00.000020 openat(AT_FDCWD, \"/a\", O_RDONLY) = 4\n\
             1 10:00:00.000030 close(3) = 0\n",
        );
        let text = trace.text.as_str();
        let names = |query: &str| -> Vec<String> {
            let matcher = QueryMatcher::new(query);
            trace
                .events
                .iter()
                .filter(|event| matcher.matches(event, text))
                .map(|event| event.name.as_str(text).to_owned())
                .collect()
        };
        assert_eq!(names("fd:3"), vec!["read", "close"]);
        assert_eq!(names("fd:5"), vec!["socket"]);
        assert_eq!(names("fd=4"), vec!["openat"]);
        assert!(names("fd:99").is_empty());
    }
}
