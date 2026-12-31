# Contributing to LapraShift

Small changes with reproducible evidence are welcome. English and Chinese are both welcome. For app support, start with the [compatibility procedure](docs/compatibility.md). Include the OS, app version, whether an instance was already running, and what you actually observed.

## Start a change

Use a short-lived topic branch for each change. If `origin` points to this repository, run `git fetch origin` to get the latest `main`. Choose one approach and adapt the example branch name and directory to your task.

- In a clean checkout, run `git switch --no-track -c docs/preview origin/main`.
- For parallel work, run `git worktree add --no-track -b docs/preview ../laprashift-preview origin/main` and work in the new directory. This leaves the current checkout untouched.

Before committing, check the name and email in `git var GIT_AUTHOR_IDENT` and `git var GIT_COMMITTER_IDENT`. If Git has no identity configured, add `-c user.name="Your Name" -c user.email="you@example.com"` after `git` for each check and the commit, using your own details.

Review `git status --short --branch` and `git diff --cached` to confirm the branch and staged changes match the task. Run `git diff --cached --check` to catch whitespace errors.

## Development setup

Install Git, rustup and the Node.js version in [.node-version](.node-version) with npm. Rustup uses [rust-toolchain.toml](rust-toolchain.toml) to select Rust, rustfmt and Clippy. See [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for platform details.

| Target | Native prerequisites |
| --- | --- |
| Windows | MSVC Rust toolchain, Visual Studio Build Tools with Desktop development with C++ and the Windows SDK, WebView2 |
| macOS | Xcode Command Line Tools and a native Rust toolchain |

Use a native checkout and native tools on each target. Keep separate build directories and `node_modules` when switching operating systems. WSL can run core tests. Use Windows tools for the Windows desktop build.

From the repository root, run the core checks.

```sh
cargo fmt --all -- --check
cargo test --locked -p lapra-core
cargo clippy --locked -p lapra-core --all-targets -- -D warnings
```

From the repository root, check the extension and the acceptance tools with synthetic inputs. These tests do not launch a browser or contact a model.

```sh
node --test apps/chrome-tests/extension.test.mjs apps/chrome-tests/popup.test.mjs apps/chrome-tests/recovery.test.mjs
node --test tools/chrome-ai-flow.test.mjs tools/chrome-schedule-flow/diagnostics.test.mjs tools/check-monitor-soak.test.mjs tools/check-windows-icons.test.mjs
```

For the desktop app, run the following from the repository root.

```sh
cd apps/desktop
npm ci
npm run tauri -- dev
```

For UI-only work, `npm run dev` serves the layout at `http://127.0.0.1:1420`. Port checks and argument generation require the native window. Run `npm test` for Vitest and Vue Test Utils with mocked Tauri calls. Run `npm run build` to type-check and build the frontend. On Windows, run from a local disk under a normal user account. Check the [preview notes](docs/windows-preview.md) if a shared workspace returns partial process counts or denies WebView initialization.

## Desktop checks

Run these from the repository root in a graphical session. The debug build runs the frontend build and skips installers.

```sh
cd apps/desktop
npm ci
npm test
npm run tauri -- build --debug --no-bundle --ci -- --locked
cd ../..
cargo test --locked -p laprashift
cargo test --locked -p laprashift --features native-smoke --test native_smoke
cargo clippy --locked --workspace --all-targets --features laprashift/native-smoke -- -D warnings
```

The [native smoke test](apps/desktop/src-tauri/tests/native_smoke.rs) embeds the built frontend in a hidden window with focus disabled. It checks the inherited default and explicit loopback probe. Windows also checks the verifier's received argument and counts preflight connections after a double click. Rebuild the frontend after UI changes. A separate Windows fixture compiles with rustc and starts without a window.

Read each ignored test's description before selecting it by name. Several Windows tests inspect installed clients or a running proxy service. Two opt-in trials launch real Discord or T3 Code clients. Avoid running the entire ignored suite on a working desktop. Report the selected tests separately from the default suite.

The hidden test uses no tray, production preferences or singleton claim. For a Windows tray measurement, manually start the release build, hide its window and run [measure-windows-tray.ps1](tools/measure-windows-tray.ps1) in PowerShell. The defaults allow 60 seconds to settle, then sample the launcher and its WebView2 descendants once per second for five minutes. CPU is relative to one logical core. If the process set changes, repeat the measurement. The script never starts or stops the launcher.

The [desktop workflow](.github/workflows/desktop.yml) runs the automated checks on Windows and macOS for pull requests and pushes to `main`. Record the actual OS, CPU architecture, WebView version and commit for manual checks. Use the [compatibility procedure](docs/compatibility.md) before claiming support for an app.

## Before a pull request

1. Keep routing decisions in [lapra-core](crates/lapra-core) and operating-system calls in [the desktop host](apps/desktop/src-tauri). Avoid exposing raw command execution to the frontend.
2. Run the core and [desktop checks](#desktop-checks) for the affected platform.
3. For UI changes, test keyboard navigation, narrow windows, both color schemes, invalid input, and switching modes during a check. Include a screenshot and identify any mocked data.
4. Update both READMEs for changes to public behavior. Commit the corresponding lockfile for dependency changes. Keep unrelated upgrades separate.
5. Report which checks ran and which still need another machine. Remove usernames, entire command lines, proxy URLs, and tokens from examples and screenshots.
6. Inspect every outgoing commit with `git log --oneline origin/main..HEAD` and `git diff --stat origin/main...HEAD`. Check author addresses as well as file contents. Keep browser profiles, model settings, private signing material, raw reports and local builds out of commits. A scanner may flag the Chrome manifest’s `key`. The [extension tests](apps/chrome-tests/extension.test.mjs) verify its public-key encoding and the resulting extension ID against the desktop registration. Keep the signing key private.
7. For a milestone, update the [shareable progress summary](docs/progress.md) with the version, user-visible changes, evidence, limits and next checks. Keep detailed reproduction steps in a separate [review note](docs/reviews/README.md) using synthetic data. Exclude local paths, machine and process identifiers, network settings, private content, raw logs and backups from the summary.

[Dependabot](.github/dependabot.yml) checks Cargo, npm and GitHub Actions weekly. Keep the Tauri API and Rust crate on compatible versions. When updating Vue Test Utils, recheck the scoped `js-beautify` override that replaces its deprecated `glob` dependency. Review [third-party notices](docs/credits.md) before shipping any binaries.

Use the [security policy](SECURITY.md) for confidential issues. Please discuss new privileged capabilities, background services, and global settings changes before implementing them.
