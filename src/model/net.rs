//! Network activity reconstructed from a trace: connections, accepted
//! peers and DNS queries.

use std::collections::HashMap;

use super::event::{Event, EventKind, Ret, Trace};
use super::payload;

/// A socket endpoint seen in the trace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Connection {
    /// The thread that made the call.
    pub pid: u32,
    /// "connect" or "accept".
    pub kind: &'static str,
    /// The endpoint, "address:port".
    pub peer: String,
    /// The return value ("0", "-1 ECONNREFUSED", the accepted fd).
    pub result: String,
}

/// The network activity of one trace.
#[derive(Default)]
pub struct NetReport {
    /// Connections and accepted peers, in trace order.
    pub connections: Vec<Connection>,
    /// DNS query names decoded from the resolver buffers.
    pub dns: Vec<String>,
    /// Failed network calls: ("connect ECONNREFUSED", count), most first.
    pub errors: Vec<(String, usize)>,
}

/// The text between `prefix` and the next `end`.
fn between<'a>(text: &'a str, prefix: &str, end: &str) -> Option<&'a str> {
    let start = text.find(prefix)? + prefix.len();
    let stop = text[start..].find(end)?;
    Some(&text[start..start + stop])
}

/// The "address:port" of a sockaddr printed in the arguments.
fn sockaddr(args: &str) -> Option<String> {
    let port = between(args, "sin_port=htons(", ")")?;
    let address = match between(args, "inet_addr(\"", "\")") {
        Some(address) => address.to_owned(),
        None => between(args, "inet_pton(AF_INET6, \"", "\"")?.to_owned(),
    };
    Some(format!("{address}:{port}"))
}

/// The `TCP:[...]` annotation after the return value (`-yy`).
fn accepted_peer(raw: &str) -> Option<&str> {
    let ret = &raw[raw.rfind('=')? + 1..];
    between(ret, "TCP:[", "]")
}

/// The QNAME of a DNS query packet.
fn dns_name(bytes: &[u8]) -> Option<String> {
    let mut labels = Vec::new();
    let mut index = 12;
    while let Some(&len) = bytes.get(index) {
        if len == 0 {
            break;
        }
        let end = index + 1 + len as usize;
        let label = std::str::from_utf8(bytes.get(index + 1..end)?).ok()?;
        labels.push(label.to_owned());
        index = end;
    }
    (!labels.is_empty()).then(|| labels.join("."))
}

/// A short result: the return value or the errno name.
fn result(event: &Event, text: &str) -> String {
    match &event.ret {
        Ret::Int(value) => value.to_string(),
        Ret::Errno(span) => format!("-1 {}", span.as_str(text)),
        Ret::Unknown => "?".to_owned(),
    }
}

/// Builds the network report by walking every event of the trace.
pub fn build(trace: &Trace) -> NetReport {
    let text = trace.text.as_str();
    let mut report = NetReport::default();
    let mut errors: HashMap<String, usize> = HashMap::new();
    for event in &trace.events {
        if event.kind != EventKind::Syscall {
            continue;
        }
        let name = event.name.as_str(text);
        let args = event.args.as_str(text);
        match name {
            "connect" | "sendto" => {
                let Some(peer) = sockaddr(args) else {
                    continue;
                };
                if let Ret::Errno(span) = &event.ret {
                    *errors
                        .entry(format!("{name} {}", span.as_str(text)))
                        .or_default() += 1;
                }
                if peer.ends_with(":53") {
                    if name == "sendto"
                        && let Some(bytes) = payload::first_buffer(name, args)
                        && let Some(qname) = dns_name(&bytes)
                        && report.dns.len() < 100
                    {
                        report.dns.push(qname);
                    }
                    continue;
                }
                if name == "connect" && report.connections.len() < 200 {
                    report.connections.push(Connection {
                        pid: event.pid,
                        kind: "connect",
                        peer,
                        result: result(event, text),
                    });
                }
            }
            "accept" | "accept4" => {
                let Some(peer) = accepted_peer(event.raw.as_str(text)) else {
                    continue;
                };
                if report.connections.len() < 200 {
                    report.connections.push(Connection {
                        pid: event.pid,
                        kind: "accept",
                        peer: peer.to_owned(),
                        result: result(event, text),
                    });
                }
            }
            _ => {}
        }
    }
    report.errors = errors.into_iter().collect();
    report
        .errors
        .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_connections_accepts_and_dns_queries() {
        let text = "\
1 10:00:00.000000 connect(3, {sa_family=AF_INET, sin_port=htons(443), sin_addr=inet_addr(\"93.184.216.34\")}, 16) = 0 <0.000100>
1 10:00:00.000100 connect(3, {sa_family=AF_INET, sin_port=htons(80), sin_addr=inet_addr(\"10.0.0.1\")}, 16) = -1 ECONNREFUSED (Connection refused) <0.000050>
1 10:00:00.000200 accept(4<TCP:[127.0.0.1:5000]>, {sa_family=AF_INET}, [16]) = 5<TCP:[127.0.0.1:5001]> <0.000010>
1 10:00:00.000300 sendto(3, \"\\x12\\x34\\x01\\x00\\x00\\x01\\x00\\x00\\x00\\x00\\x00\\x00\\x07example\\x03com\\x00\", 29, 0, {sa_family=AF_INET, sin_port=htons(53), sin_addr=inet_addr(\"8.8.8.8\")}, 16) = 29 <0.000020>
";
        let trace = crate::model::parse(text);
        let report = build(&trace);
        let peers: Vec<(&str, &str)> = report
            .connections
            .iter()
            .map(|c| (c.kind, c.peer.as_str()))
            .collect();
        assert_eq!(
            peers,
            vec![
                ("connect", "93.184.216.34:443"),
                // A failed connect is still a connection attempt, with its
                // error as the result (and counted in the errors list too).
                ("connect", "10.0.0.1:80"),
                ("accept", "127.0.0.1:5001"),
            ]
        );
        assert_eq!(report.connections[1].result, "-1 ECONNREFUSED");
        assert_eq!(report.connections[2].result, "5", "the accepted fd");
        assert_eq!(report.dns, vec!["example.com"]);
        assert_eq!(report.errors, vec![("connect ECONNREFUSED".to_owned(), 1)]);
    }

    #[test]
    fn an_empty_trace_has_no_network() {
        let report = build(&crate::model::parse(""));
        assert!(report.connections.is_empty());
        assert!(report.dns.is_empty());
        assert!(report.errors.is_empty());
    }
}
