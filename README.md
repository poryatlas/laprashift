![LapraShift](docs/assets/laprashift-banner.png)

# LapraShift

[简体中文](README.zh-CN.md) · [Roadmap](ROADMAP.md) · [Architecture](docs/architecture.md) · [Contributing](CONTRIBUTING.md)

Choose a local proxy for one desktop app while leaving system-wide proxy settings alone.

Imagine your browser following the system proxy while a second app uses Mihomo on `127.0.0.1:10808`. LapraShift aims to make that choice at launch, with a separate setting for each supported app.

**Development preview.** The desktop prototype previews Chromium arguments and checks whether a local TCP port accepts a connection. If the preview fails, select **重新生成** to retry without repeating the TCP check. App selection, launching, and saved rules are planned. No installer or verified app support yet.

## Two choices per app

| Choice | Behavior at launch |
| --- | --- |
| Keep existing settings | Add no proxy flags. An app that normally follows the system proxy keeps doing so. |
| Use a local proxy | For a compatible app, pass an HTTP proxy on IPv4 loopback. Use Mihomo's HTTP or mixed port, or another compatible listener. |

A reachable port does not establish which service is listening or whether an app used it. Apps with an existing instance may ignore new arguments. See the [compatibility checklist](docs/compatibility.md) for what counts as verified.

## Run from source

The first targets are Windows and macOS. Install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/), rustup, and the Node.js version in [.node-version](.node-version). Rustup reads [rust-toolchain.toml](rust-toolchain.toml) automatically. From the repository root, run the following in a native terminal.

```sh
cd apps/desktop
npm ci
npm run tauri -- dev
```

In the same folder, `npm run dev` serves a layout preview with native commands disabled. Use `npm test` for the Vue tests. Run `cargo test --locked -p lapra-core` at the repository root for the Rust core. The [contributing guide](CONTRIBUTING.md#desktop-checks) covers the native window test.

## Project map

- [Desktop](apps/desktop) contains the Vue interface and Tauri host.
- [Core](crates/lapra-core) builds launch arguments without starting a process.
- [Design notes](docs/research.md) explain the product and UI choices.
- [Roadmap](ROADMAP.md) starts with Windows and macOS. Shell sessions, single commands, and Linux follow the desktop milestones.

[Report a bug](https://github.com/poryatlas/laprashift/issues/new/choose) · [Security](SECURITY.md) · [MIT license](LICENSE) · [Artwork and notices](docs/credits.md)
