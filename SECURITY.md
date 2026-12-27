# Security policy

LapraShift is in development. Reports against the current `main` branch are the most useful. No stable release is available yet.

## Report privately

Use [GitHub's private vulnerability reporting form](https://github.com/poryatlas/laprashift/security/advisories/new) if it is enabled. If the form is unavailable, open a public issue requesting a private contact channel. Leave out technical details until a private channel is available.

In private, include the affected commit, OS version, observed impact, and minimal reproduction using test data. Remove proxy credentials, tokens, private URLs, user paths, and unrelated process information.

## Current boundaries

- The desktop preview accepts a port number on IPv4 loopback. A TCP check sends no application data and does not authenticate a proxy.
- The preview has no command for launching programs, changing system proxy settings, or reading proxy credentials.
- Report unexpected external connections, process execution, privileged prompts, or exposure of local information privately.

For ordinary app compatibility issues, use the [desktop bug form](https://github.com/poryatlas/laprashift/issues/new/choose).
