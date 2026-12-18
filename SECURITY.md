# Security

## Supported versions

Only the latest release receives fixes.

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's private vulnerability report
("Report a vulnerability" under the Security tab of the repository) or contact
the maintainer directly.

Include the Syslumen version (`syslumen --version`), the affected command or
screen, and a minimal trace file or input that reproduces the problem.

Syslumen parses untrusted trace files and never touches the network, so the
most likely issues are parser panics, excessive memory use, or escaping
mistakes in the CSV, JSON, Markdown and HTML exports. Reports about those are
welcome.

Reports are acknowledged within a few days and fixed in the next patch release,
crediting the reporter unless they prefer otherwise.
