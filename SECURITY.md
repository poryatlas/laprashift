# Security policy

LapraShift is in development. Reports against the current `main` branch are the most useful. No stable release is available yet.

## Report privately

Use [GitHub's private vulnerability reporting form](https://github.com/poryatlas/laprashift/security/advisories/new) if it is enabled. If the form is unavailable, open a public issue requesting a private contact channel. Leave out technical details until a private channel is available.

In private, include the affected commit, OS version, observed impact, and minimal reproduction using test data. Remove proxy credentials, tokens, private URLs, user paths, and unrelated process information.

## Current boundaries

- A local TCP check connects to IPv4 loopback, sends no application data and does not authenticate a proxy. On Windows, remote quality checks require confirmation and send HTTPS requests through the selected local proxy to built-in destinations.
- The Windows preview keeps launching and quitting separate. Tray shortcuts start apps that are closed. Quitting a verified Discord Stable or T3 Code (Beta) instance requires confirmation. Force quit is a separate action for one app at a time and can discard unsaved work. LapraShift leaves system proxy settings unchanged.
- The optional [Chrome extension](docs/windows-preview.md#chrome-管理中心) can change the proxy for all regular windows in a profile. Disconnecting can leave that setting in place. Release control before disabling the extension. Tab titles, hostnames, protection rules and profile aliases can reveal private information.
- [AI integrations](docs/ai-services.md#credentials) are optional. Review the recipient and input before sending. Windows Credential Manager holds app-managed keys. Pi uses its own authorization and may send a working directory containing your username.
- Keep preferences, AI configuration files, backups, browser profiles, database files, screenshots and raw test output private. Preview the redacted summary before sharing it. Use synthetic data in test reports.
- Report unexpected external connections, process execution, privileged prompts, or exposure of local information privately.

For ordinary app compatibility issues, use the [desktop bug form](https://github.com/poryatlas/laprashift/issues/new/choose).
