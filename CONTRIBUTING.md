# Contributing to LapraShift

Small changes with reproducible evidence are welcome. English and Chinese are both welcome. For app support, start with the [compatibility procedure](docs/compatibility.md). Include the OS, app version, whether an instance was already running, and what you actually observed.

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

For the desktop app, run the following from the repository root.

```sh
cd apps/desktop
npm ci
npm run tauri -- dev
```

For UI-only work, `npm run dev` serves the layout at `http://127.0.0.1:1420`. Port checks and argument generation require the native window. Run `npm test` for Vitest and Vue Test Utils with mocked Tauri calls. Run `npm run build` to type-check and build the frontend.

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

The [native smoke test](apps/desktop/src-tauri/tests/native_smoke.rs) embeds the built frontend. It opens the main window, enters a temporary IPv4 loopback port, verifies the generated argument, clicks the check button and confirms a connection reached the listener. Rebuild the frontend after UI changes. The test closes its window automatically.

The [desktop workflow](.github/workflows/desktop.yml) runs these checks on Windows and macOS for pull requests and pushes to `main`. Record the actual OS, CPU architecture, WebView version and commit for manual checks. Use the [compatibility procedure](docs/compatibility.md) before claiming support for an app.

## Before a pull request

1. Keep routing decisions in [lapra-core](crates/lapra-core) and operating-system calls in [the desktop host](apps/desktop/src-tauri). Avoid exposing raw command execution to the frontend.
2. Run the core and [desktop checks](#desktop-checks) for the affected platform.
3. For UI changes, test keyboard navigation, narrow windows, both color schemes, invalid input, and switching modes during a check. Include a screenshot and identify any mocked data.
4. Update both READMEs for changes to public behavior. Commit the corresponding lockfile for dependency changes. Keep unrelated upgrades separate.
5. Report which checks ran and which still need another machine. Remove usernames, entire command lines, proxy URLs, and tokens from examples and screenshots.

[Dependabot](.github/dependabot.yml) checks Cargo, npm and GitHub Actions weekly. Keep the Tauri API and Rust crate on compatible versions. When updating Vue Test Utils, recheck the scoped `js-beautify` override that replaces its deprecated `glob` dependency. Review [third-party notices](docs/credits.md) before shipping any binaries.

Use the [security policy](SECURITY.md) for confidential issues. Please discuss new privileged capabilities, background services, and global settings changes before implementing them.
