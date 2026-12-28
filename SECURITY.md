# Security policy

LapraShift is in development. Reports against the current `main` branch are the most useful. No stable release is available yet.

## Report privately

Use [GitHub's private vulnerability reporting form](https://github.com/poryatlas/laprashift/security/advisories/new) if it is enabled. If the form is unavailable, open a public issue requesting a private contact channel. Leave out technical details until a private channel is available.

In private, include the affected commit, OS version, observed impact, and minimal reproduction using test data. Remove proxy credentials, tokens, private URLs, user paths, and unrelated process information.

## Current boundaries

- A local TCP check connects to IPv4 loopback, sends no application data and does not authenticate a proxy. On Windows, remote quality checks require confirmation and send HTTPS requests through the selected local proxy to built-in destinations.
- The Windows preview supports launching selected and saved programs. A tray shortcut can start several apps in one action. Graceful restart requires a separate confirmation and is limited to supported Discord and T3 Code builds. The preview leaves system proxy settings unchanged.
- Preferences, backups, monitoring history and screenshots may contain local paths, application names or network details. Share the reviewed summary only. Keep raw records and backups private.
- Report unexpected external connections, process execution, privileged prompts, or exposure of local information privately.

For ordinary app compatibility issues, use the [desktop bug form](https://github.com/poryatlas/laprashift/issues/new/choose).
