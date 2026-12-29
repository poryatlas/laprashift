<h1 align="center"><a id="laprashift"></a><img src="docs/assets/laprashift-banner.webp" width="100%" alt="LapraShift — Lapras carries a trainer toward a lighthouse"></h1>

<p align="center">LapraShift lets you choose a local proxy for a Windows app without changing the system proxy.</p>

<p align="center"><strong><a href="docs/windows-preview.md#开始试用" title="Windows x64 preview guide (in Chinese)">Quick start</a></strong> · English · <a href="README.zh-CN.md">简体中文</a></p>

**The Windows x64 preview requires WebView2.** Extract the unsigned portable build and open `LapraShift.exe`, or [run from source](#run-from-source).

In the native window, select **内置验证程序** (built-in verifier), leave **沿用原设置** (keep existing settings) selected and click **仅本次启动** (launch once). Look for “验证程序已收到预览中的参数” in the results. This checks argument delivery without a proxy, sign-in or administrator privileges. It saves no launch preference.

For example, Discord can keep its existing settings while another app uses Mihomo on `127.0.0.1:10808`. Your proxy tool handles site routing. A separate [Chrome proposal](docs/chrome.md) explores switching proxies while Chrome runs, monitoring memory and organizing tabs.

**Windows x64 0.3.0-preview.6** protects settings during failed upgrades and reports sample coverage. It includes [launch groups and tray shortcuts](docs/interaction-design.md#quick). In App Overview, organize saved apps into up to 12 groups. Right-click the tray icon to start a group or a single app. Groups appear first, followed by apps ordered by recent launch activity in this session. LapraShift rechecks each app’s identity and chosen proxy. Tray shortcuts only start apps that are currently closed. They never restart a running app. If an item is skipped or fails, the main window opens for review.

[Migration and Backup](docs/interaction-design.md#transfer) can add a local `10808` endpoint and missing presets for recognized T3 Code, Discord and ChatGPT / Codex installations. Existing preferences stay in place. You can back up settings on this PC, undo the latest preset or restore operation, or return to the settings saved before upgrading to format v3. Settings backups exclude history.

**Recovery from a damaged settings file cannot be undone.** Only a valid manual backup can replace it. In Migration and Backup, select **预览备份** (preview backup), review the apps, endpoints and groups, then select **恢复手动备份** (restore manual backup) and confirm. LapraShift saves the damaged file separately and keeps the previous undo point.

To archive legacy history, stop the old launcher’s recorder and select copies of `monitor.sqlite3` and `quality.sqlite3` one at a time. Copy each matching `-wal` file alongside its database if present. Preview the UTC daily totals before importing. Each category has one local archive, separate from current statistics. Keep the originals for details and rollback. See the [verification notes and limits](docs/compatibility.md#quick-preview).

The [Event Center](docs/interaction-design.md#journal) introduced in preview 4 covers launch, quality, traffic and resource events. Search the latest 300 events in the selected period by app, node or event, or filter by source, level and port. Launch events cover only the current run. See the [preview 4 verification notes](docs/compatibility.md#journal-preview).

Preview the redacted report before copying or exporting it. It lists archived and in-memory sample counts and warns when earlier checks have expired from the 120-sample buffer. Recommendations use available traffic and resource alerts across the selected period, including alerts outside the latest 300 timeline rows. Search and filters affect only the list. Export creates a text file in the local `Reports` folder. See the [verification notes](docs/compatibility.md#stability-preview).

[Traffic History](docs/interaction-design.md#traffic) supports Clash Verge Rev and is off by default. Enter the local proxy port (default `10808`) or choose a named endpoint. Select a sampling interval of 5, 10 or 30 seconds (default 10). You can turn off saved app tracking before confirming in Windows. LapraShift reads existing connections and latency measurements through a local named pipe. It sends no test traffic and leaves routing unchanged.

While recording, choose a tracked app and an expected node observed during this run. Three consecutive samples showing only other nodes trigger an alert. An uncertain sample or one that includes the expected node resets the count. You can include direct connections, which are ignored by default and always included when you select `DIRECT`. The check ends when recording stops.

LapraShift reads the core’s latency history at most once a minute and uses measurements from the past 10 minutes. Three consecutive readings at or above the threshold for one node trigger an alert. Each measurement timestamp counts once. Choose 300, 500 (default) or 1000 ms, or disable the alert. These readings cannot establish an app’s own round-trip time. Alerts appear in the window and tray without system pop-ups.

Filter estimates by time, app, port or node. Select one app to see CPU and working set trends. The core total covers all its listeners. App estimates cover only matching loopback TCP connections on the chosen port and can miss short connections.

When app tracking is enabled, the same samples can flag sustained working set growth, high CPU usage or a substantial rise in process count. Check the app’s workload before drawing conclusions. Working set growth alone cannot establish a memory leak.

Recording continues in the tray until you stop it or quit. It stays off on restart. Review up to seven days of local minute summaries, including connection ages, group replacements and recovery events. Filter up to 120 recent events by type, then preview and copy a redacted summary. LapraShift removes older records when reading or recording history. After stopping, you can confirm deletion of all traffic history and related events, including those outside the current filters.

The **diagnostics center** is separate and off by default. A manual check makes one local TCP connection. With Windows confirmation you can send an HTTPS `HEAD` request through the proxy to a fixed Microsoft or Cloudflare URL. The proxy and target may log the request. You can compare a saved app’s current connections with the tested port. A successful check alone cannot verify the app’s traffic.

Optional checks every 30, 60 or 300 seconds continue in the tray. Stop them from the window or tray. A request in progress may finish and its result is discarded. The diagnostics center flags three consecutive failures and records the next recovery. By default it keeps only the latest 120 samples and 60 events in memory. Select **Save quality history locally** before starting to review up to seven days of results by port and target in the Event Center.

Clearing the Event Center deletes saved quality history and this run’s launch events. Clear current samples in the diagnostics center and traffic and resource history in Traffic History. Exported files remain on disk.

ChatGPT / Codex and Skydive share a desktop host. You can save one cold-launch entry for that host. Changing it also updates the tray and every group that includes the host. Both entries require the verified OpenAI.Codex 26.1218.6710.0 Store package and its registered `chatgpt-desktop.exe` alias. Skydive also requires a matching package manifest and adds the fixed `--open-skydive` argument. LapraShift skips running hosts, never restarts them and excludes independent CLI processes. Both entry points still need isolated tests of actual cold launch and proxy use.

Compatible apps can share a named HTTP or mixed port on `127.0.0.1`. Review which apps use an endpoint before confirming a change. It affects their next cold launch through LapraShift and leaves running instances alone.

Open App Overview for a single snapshot of saved apps, their next launch settings and observed loopback connections. Turn on live monitoring to track CPU, working set and process count. To review checks before starting several apps, select them or a saved group in this window and confirm. LapraShift skips apps that are already running. Closing the window pauses live app monitoring and keeps LapraShift in the tray by default. When hidden, it asks WebView2 to suspend. It starts manually and registers no login task.

Graceful restart is limited to verified installations of T3 Code (Beta) 0.1.18.0 and Discord Stable 1.0.9275. Restart requires a second Windows confirmation with **Cancel** selected by default. LapraShift never forces an app to quit. This restart workflow still needs testing with both clients. Earlier cold launches restored T3’s WSL workspace and Discord’s gateway session. Model traffic and message sync remain unverified.

Telegram Desktop and ordinary local executables can launch with existing settings. Unverified Codex, T3 and Discord builds support inspection only. Other platforms retain standalone argument preview and TCP checks.

See the [Windows preview guide](docs/windows-preview.md), [product plan](docs/product-plan.md) and [compatibility matrix](docs/compatibility.md) for scope, checks and limitations.

## Two choices per app

| Choice | Behavior at launch |
| --- | --- |
| Keep existing settings | Add no proxy flags. An app that normally follows the system proxy keeps doing so. |
| Use a local proxy | For a compatible app, pass an HTTP proxy on IPv4 loopback. Use Mihomo's HTTP or mixed port, or another compatible listener. |

Replace the example `10808` with your HTTP or mixed port. SOCKS-only ports are unsupported. A reachable port does not establish which service is listening or whether an app used it. Apps with an existing instance may ignore new arguments. See the [compatibility checklist](docs/compatibility.md) for what counts as verified.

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
