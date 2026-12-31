<h1 align="center"><a id="laprashift"></a><img src="docs/assets/laprashift-banner.webp" width="100%" alt="LapraShift — 乘龙载着训练家渡海，朝灯塔前进"></h1>

<p align="center">LapraShift 让你为单个 Windows 应用选择本机代理，无需修改系统代理。</p>

<p align="center"><strong><a href="docs/windows-preview.md#开始试用" title="Windows x64 预览版试用说明">快速开始</a></strong> · <a href="README.md">English</a> · 简体中文</p>

**Windows x64 · 0.4.0-rc.9** 是未签名的候选版。已有便携包时，完整解压到本地目录，确认已安装 WebView2，打开 `LapraShift.exe`。也可以[从源码运行](#从源码运行)。

在首页进入「启动与检查」，选择「内置验证程序」，保留「沿用原设置」，点击「仅本次启动」。看到「验证程序已收到预览中的参数」就完成了首次验证。这一步无需代理、登录或管理员权限，也不会保存启动偏好。

## 每个应用有两种选择

- **沿用原设置**。启动时不添加代理参数。原本跟随系统代理的应用继续跟随系统。
- **指定本机代理**。让支持的应用使用 `127.0.0.1` 上的 HTTP 或 mixed 端口。例如，Discord 保留原线路，另一款应用使用 Mihomo 的本机代理。请把示例端口 `10808` 换成实际值，纯 SOCKS 端口不适用。

TCP 检查只能确认本机端口可连接。后台已有实例还可能忽略新参数。各平台的实测范围见[兼容矩阵](docs/compatibility.md#current)。

## Windows 预览版

| 想做什么 | 使用方法与限制 |
| --- | --- |
| 启动常用应用 | 保存启动偏好或组合后，从托盘补开未运行的应用。对核验通过的 Discord Stable 和 T3 Code (Beta)，点「结束」并确认。退出后再点「启动」即可使用新入口。 |
| [应用更新后保留设置](docs/windows-preview.md#relink) | Discord、T3 Code 和商店版 ChatGPT / Codex 常规升级通过核验后沿用代理与组合。路径变化时在「应用与组合」点「重新关联」。Skydive 和 Codex 共用宿主，两种入口的真实冷启动都待验证。 |
| [管理 Chrome](docs/chrome.md) | 无需扩展即可创建独立环境、分别指定启动入口并监控内存。可选扩展支持在运行中按资料切换代理。标签管理需要单独授权。可选定时分组，休眠和关闭仍需确认。 |
| [排查连接问题](docs/windows-preview.md#monitoring) | Clash Verge Rev 流量记录与定时质量检测默认关闭，开启后可在托盘继续运行。远程检测需确认。分享前请先预览事件中心的脱敏报告。 |
| [升级与回退](docs/windows-preview.md#switch-preview) | 切换版本前先备份设置，历史和 AI 凭据需单独处理。主设置损坏时只能从有效的手动备份恢复，这次恢复无法撤销。 |

**退出前**，如果不再使用 Chrome 代理，请先交还控制。断开扩展仍会保留代理设置。关闭主窗口默认收起到托盘，完全退出请使用托盘菜单。

**AI 服务可选**。默认使用本地规则。标签分组和资源分析可接入可信的 Pi CLI 或 OpenAI 兼容服务。每次发送前核对接收地址、模型和数据。Pi 可能附加含用户名的工作目录。凭据与迁移方式见 [AI 服务说明](docs/ai-services.md)。

详见 [Windows 试用指南](docs/windows-preview.md)和[验收记录](docs/reviews/README.md)。其他平台目前提供参数预览和本机 TCP 检查。

## 从源码运行

启动应用和运行内置验证程序目前需要 Windows。macOS 原生窗口提供参数预览和 TCP 端口检测。先准备 [Tauri 原生开发环境](https://v2.tauri.app/start/prerequisites/)、rustup 和 [.node-version](.node-version) 指定的 Node.js。rustup 会自动读取 [Rust 工具链配置](rust-toolchain.toml)。在目标系统的终端里从仓库根目录执行以下命令。

```sh
cd apps/desktop
npm ci
npm run tauri -- dev
```

在同一目录运行 `npm run dev` 可查看禁用原生能力的浏览器布局，`npm test` 可运行 Vue 测试。核心测试在仓库根目录运行 `cargo test --locked -p lapra-core`。原生窗口测试见[参与开发](CONTRIBUTING.md#desktop-checks)。

## 从哪里开始

[进展摘要](docs/progress.md) · [架构](docs/architecture.md) · [参与开发](CONTRIBUTING.md)

- [桌面端](apps/desktop) 包含 Vue 界面和 Tauri 原生入口。
- [Rust 核心](crates/lapra-core) 负责参数生成和本机地址约束。
- [社区调研与界面设计](docs/research.md) 记录参考项目、取舍和界面原型。
- [路线图](ROADMAP.md) 先完成 Windows 和 macOS 的日常使用流程，随后再评估终端会话、单条命令及 Linux。

[反馈问题](https://github.com/poryatlas/laprashift/issues/new/choose) · [安全反馈](SECURITY.md) · [MIT 许可](LICENSE) · [美术与第三方声明](docs/credits.md)
