# Security Policy

## Supported Versions

Security fixes are provided for the current and previous minor release lines:

| Version | Supported |
| ------- | --------- |
| `0.3.x` | Yes       |
| `0.2.x` | Yes       |
| `0.1.x` | No        |

## Reporting a Vulnerability

Please report security vulnerabilities privately through [GitHub Security Advisories](https://github.com/concacotdua/tre-framework/security/advisories/new) for `concacotdua/tre-framework`.

**Do not** disclose vulnerability details in public GitHub issues, pull requests, or discussions.

When submitting a report, please include:

- Affected Tre version or commit SHA (`tre --version`)
- Operating system, architecture, and Gióng I/O driver (`kqueue`, `epoll`, or `io_uring`)
- Potential impact and attack scenario
- Minimal reproduction steps against an environment you control
- Any suggested mitigation or patch (optional)

Please remove credentials, session cookies, tokens, and personal data from any logs or attachments.

## Response SLA

- **Acknowledgement:** Within **2 business days** of submission
- **Initial triage & severity assessment:** Within **5 business days**
- **Status updates:** At least every **7 days** while a fix is in progress
- **Coordinated disclosure:** We will coordinate a fix, release, and public advisory timeline with the reporter before publishing details.
