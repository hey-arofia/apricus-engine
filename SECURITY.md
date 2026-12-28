# Security Policy

Apricus Engine is pre-1.0 and under active development. Security fixes are made against the latest code on the default branch.

## Supported Versions

| Version | Supported |
| --- | --- |
| Latest commit on the default branch | Yes |
| 0.4.x releases | Best effort |

No long-term support branches are guaranteed while the project is experimental.

## Reporting a Vulnerability

Do not open a public issue, discussion, or pull request for a security vulnerability.

Report vulnerabilities privately by email to [arofia01@gmail.com](mailto:arofia01@gmail.com). Use a clear subject such as "Apricus Engine security report".

Please include:

- A description of the vulnerability and its potential impact
- The affected version, commit, or branch
- Steps to reproduce or a minimal proof of concept
- Platform, toolchain, and build configuration details
- Any suggested fix or mitigation, if you have one

Please avoid including unrelated sensitive personal data.

## What to Expect

The maintainer will acknowledge the report and follow up by email. Valid reports will be investigated and fixed on the default branch, with credit offered unless you prefer to remain anonymous. Please allow reasonable time for a response and for a fix before public disclosure.

## Scope

Security reports are especially relevant for:

- Memory safety or undefined behavior in the C++ renderer, shell, pixel buffer, or PNG handling
- Panics, crashes, hangs, or unbounded resource use during HTML parsing, CSS parsing, selector matching, style computation, or layout computation on untrusted input
- FFI boundary issues in `apricus-ffi`
- Path handling or output issues in the shell and PNG writer

Vendored third-party test fixtures under `crates/apricus-html/tests/html5lib-tests` and `crates/apricus-css/tests/wpt` are not maintained by this project. Report issues in those fixtures to their upstream projects.
