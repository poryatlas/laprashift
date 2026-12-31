<h1 align="center"><a id="laprashift"></a><img src="docs/assets/laprashift-banner.webp" width="100%" alt="LapraShift — Lapras carries a trainer toward a lighthouse"></h1>

<p align="center">LapraShift lets you choose a local proxy for a Windows app without changing the system proxy.</p>

<p align="center"><strong><a href="docs/windows-quick-start.md">Quick start</a></strong> · English · <a href="README.zh-CN.md">简体中文</a></p>

**Windows x64 · 0.4.0-rc.9** is an unsigned release candidate. If you already have the portable build, extract it to a local folder and open `LapraShift.exe`. You need WebView2. You can also [run from source](#run-from-source).

On the home page, open **启动与检查** (Launch and check). Select **内置验证程序** (built-in verifier), keep **沿用原设置** selected and click **仅本次启动**. The result **验证程序已收到预览中的参数** confirms the verifier received the previewed arguments. This check needs no proxy, sign-in or administrator privileges and saves no preference.

## Two choices per app

- **Keep existing settings** to launch without adding proxy flags. An app that follows the system proxy will keep doing so.
- **Use a local proxy** to pass a compatible app an HTTP or mixed port on `127.0.0.1`. For example, keep Discord on its existing route and launch another app through Mihomo. Replace the example port `10808` with your own. A SOCKS-only listener is unsuitable.

A TCP check only tells you whether something is listening. An existing instance can ignore new launch options. See the [compatibility matrix](docs/compatibility.md#current) for what has been tested on each platform.

## Windows preview

| Task | What to expect |
| --- | --- |
| Launch saved apps | Save an app or group and start closed apps from the tray. For verified Discord Stable and T3 Code (Beta) builds, choose **结束** (Quit) and confirm. Once the app exits, choose **启动** (Start) to use the new route. |
| [Keep settings after an update](docs/windows-preview.md#relink) | Verified updates to Discord, T3 Code and Store versions of ChatGPT / Codex keep their routes and groups. Review a changed installation in **应用与组合 → 重新关联**. Skydive shares the Codex host. Both launch paths still need real cold-start tests. |
| [Manage Chrome](docs/chrome.md) | Create separate Chrome environments with their own launch routes and monitor memory without an extension. The optional extension can switch the proxy for a running profile. Tab access requires separate consent. Scheduled grouping is optional. Closing and discarding tabs require confirmation. |
| [Check connections](docs/windows-preview.md#monitoring) | Traffic history for Clash Verge Rev and periodic quality checks are off by default. They can keep running in the tray. Remote checks require confirmation. Review the redacted event report before sharing it. |
| [Back up and roll back](docs/windows-preview.md#switch-preview) | Back up settings before switching builds. History and AI credentials need separate handling. Restoring a damaged settings file from a valid manual backup cannot be undone. |

**Before you quit**, release any Chrome proxy override you no longer want. Disconnecting leaves the override in place. Closing the main window normally hides it in the tray. Use the tray menu to exit.

**AI is optional.** Rules work offline. For tab grouping or resource analysis, you can configure a trusted Pi CLI or an OpenAI-compatible service. Review the destination, model and data before sending. Pi may add a working directory containing your username. [AI settings and privacy](docs/ai-services.md) explain credentials and migration.

The [Windows guide](docs/windows-preview.md) and [acceptance notes](docs/reviews/README.md) are in Chinese. Other platforms currently offer argument preview and local TCP checks.

## Run from source

App launching and the built-in verifier currently require Windows. On macOS, the native window offers argument previews and TCP port checks. Install the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/), rustup, and the Node.js version in [.node-version](.node-version). Rustup reads [rust-toolchain.toml](rust-toolchain.toml) automatically. From the repository root, run the following in a native terminal.

```sh
cd apps/desktop
npm ci
npm run tauri -- dev
```

In the same folder, `npm run dev` serves a layout preview with native commands disabled. Use `npm test` for the Vue tests. Run `cargo test --locked -p lapra-core` at the repository root for the Rust core. The [contributing guide](CONTRIBUTING.md#desktop-checks) covers the native window test.

## Project map

[Progress summary (中文)](docs/progress.md) · [Architecture](docs/architecture.md) · [Contributing](CONTRIBUTING.md)

- [Desktop](apps/desktop) contains the Vue interface and Tauri host.
- [Core](crates/lapra-core) builds launch arguments without starting a process.
- [Design notes](docs/research.md) explain the product and UI choices.
- [Roadmap](ROADMAP.md) starts with Windows and macOS. Shell sessions, single commands, and Linux follow the desktop milestones.

[Report a bug](https://github.com/poryatlas/laprashift/issues/new/choose) · [Security](SECURITY.md) · [MIT license](LICENSE) · [Artwork and notices](docs/credits.md)
