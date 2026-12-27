# Security Policy

Protect [CLI credentials](docs/cli/commands.md), CA trust and downloaded plaintext. Never attach credential files, authentication headers, private keys or entire profile directories to reports. Logout only removes a local copy.

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities, credential leaks, or cryptographic flaws.

Report security issues privately to the repository maintainer via GitHub Security Advisories or direct private contact.

## Scope & Current Status

MeshDrive is pre-release software. Review the [security boundaries](docs/security/secure-cluster.md) before deployment. Development mode exposes data and credentials. Phase 6 has no external security certification. Keep production secrets and data out of test clusters and vulnerability reports.
