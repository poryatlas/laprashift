![LapraShift](docs/assets/laprashift-banner.png)

# LapraShift

[English](README.md) · [路线图](ROADMAP.md) · [架构](docs/architecture.md) · [参与开发](CONTRIBUTING.md)

让不同的桌面应用各自选择代理，系统代理保持原样。

例如，浏览器继续跟随系统代理，另一个应用通过 Mihomo 的 `127.0.0.1:10808` 访问网络。LapraShift 的目标是把这个选择保存到每个受支持的应用，在下次启动时使用。

**当前为开发预览。** 桌面原型提供 Chromium 参数预览和本机 TCP 端口检测。预览失败时可点击“重新生成”，无需重复检测端口。选择应用、启动应用、保存规则尚在规划中。暂无安装包，也没有已验证兼容的应用。

## 每个应用有两种选择

| 方式 | 下次启动时的行为 |
| --- | --- |
| 沿用原设置 | 不额外传代理参数。原本跟随系统的应用继续跟随系统，应用自带的设置也保留。 |
| 指定本机代理 | 对支持的应用指定本机 HTTP 代理。可填写 Mihomo 的 HTTP 或 mixed 端口，或其他兼容服务的端口。 |

`10808` 是可改的示例值，请填写本机实际端口。纯 SOCKS 端口不适用。端口连通无法证明代理协议正确或应用流量已通过它。已在后台运行的实例还可能忽略新参数。详见[兼容性验证](docs/compatibility.md)。

## 从源码运行

首批目标为 Windows 和 macOS。先准备 [Tauri 原生开发环境](https://v2.tauri.app/start/prerequisites/)、rustup 和 [.node-version](.node-version) 指定的 Node.js。rustup 会自动读取 [Rust 工具链配置](rust-toolchain.toml)。在目标系统的终端里从仓库根目录执行以下命令。

```sh
cd apps/desktop
npm ci
npm run tauri -- dev
```

在同一目录运行 `npm run dev` 可查看禁用原生能力的浏览器布局，`npm test` 可运行 Vue 测试。核心测试在仓库根目录运行 `cargo test --locked -p lapra-core`。原生窗口测试见[参与开发](CONTRIBUTING.md#desktop-checks)。

## 从哪里开始

- [桌面端](apps/desktop) 包含 Vue 界面和 Tauri 原生入口。
- [Rust 核心](crates/lapra-core) 负责参数生成和本机地址约束。
- [社区调研与界面设计](docs/research.md) 记录参考项目、取舍和界面原型。
- [路线图](ROADMAP.md) 先完成 Windows 和 macOS 的日常使用流程，随后再评估终端会话、单条命令及 Linux。

[反馈问题](https://github.com/poryatlas/laprashift/issues/new/choose) · [安全反馈](SECURITY.md) · [MIT 许可](LICENSE) · [美术与第三方声明](docs/credits.md)
