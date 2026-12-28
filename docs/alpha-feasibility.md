# 0.1 单次启动的可行性与开源选型

[路线图](../ROADMAP.md#alpha) · [交互流程](interaction-design.md#single-launch) · [双端验收](compatibility.md#alpha-checks) · [性能预算](architecture.md#performance)

**建议先验证真实请求能否跟随本次启动，再投入完整界面。** 应用选择、参数生成和按次探测都有现成组件。最大的不确定性在客户端内部，负责界面、模型请求、消息同步和更新的进程可能各自选择网络入口。Windows 已完成 [Discord 四组启动对照](compatibility.md#discord-win-trial)，业务操作仍待验证。

## 哪些值得先做

| 对象 | 判断 | 第一项需要拿到的证据 |
| --- | --- | --- |
| 普通 Windows `.exe` 与 macOS `.app` | 启动机制明确，优先复用 | 用受控测试应用确认一个新实例收到预览中的参数，沿用原设置时无新增参数 |
| Codex 桌面 | 首要实验，按安装渠道区分 | 新宿主确实启动，能把一次模型请求及完整流式回复归到指定入口。单独检查共享宿主和独立 CLI |
| Discord 桌面 | 首批实验，官方提示代理不兼容 | 用新消息和断线后再次同步分别验收。排除更新器、语音与视频，结果只适用于所测版本 |
| Telegram Desktop | 可选，先核对应用内设置 | 如需改动[内置代理](https://core.telegram.org/proxy/)才能生效，记录为手动配置，不计为单次启动通过 |
| 诊断 | 启动结果和 TCP 可达可做，连接归属有条件 | 用已知进程、同名副本与短连接核对误归属。证据不足时明确显示未知 |

<a id="clients"></a>

## 先验证两个客户端

### Codex 需要分别验证宿主与模型请求

当前工作会话保持运行时，先做[隔离条件评估](product-plan.md#codex)和受控测试。后台或最小化启动只涉及窗口显示，不能当作资料与宿主已隔离的证据。

**[Windows 0.3.0-preview.5](compatibility.md#quick-preview) 的实验范围。** ChatGPT / Codex 与 Skydive 共用 OpenAI.Codex 26.1218.6710.0 x64 商店包中的桌面宿主，只能保存一个冷启动入口。Skydive 另核验包清单，再通过同一 `chatgpt-desktop.exe` 别名传入固定参数 `--open-skydive`。已有共享实例时跳过，不从总览或托盘重启。独立 CLI 不参与。

两个入口的真实冷启动和代理使用均待验证。隔离环境中每轮先确认没有共享实例，分别核对别名转交、新宿主、目标窗口和进程环境。对同一入口比较沿用原设置与指定端口，Skydive 各轮保留固定参数。再单独核对目标业务请求与回复。清单匹配、受控程序收参或成功打开窗口都不足以通过 A6。

上游 CLI 的 [Windows 启动实现](https://github.com/openai/codex/blob/main/codex-rs/cli/src/desktop_app/windows.rs)查找应用 ID 并通过 `codex://` 唤起客户端。[macOS 实现](https://github.com/openai/codex/blob/main/codex-rs/cli/src/desktop_app/mac.rs)同时检查 ChatGPT.app 和 Codex.app，可借鉴应用包识别与身份核对。发现客户端、打开窗口和创建带指定环境的新进程是三个独立的验证点。

| 安装形式 | 首选实验 | 失败时的产品行为 |
| --- | --- | --- |
| Windows 普通程序 | 核对完整路径、版本和安装来源。用 [Rust Command](https://doc.rust-lang.org/std/process/struct.Command.html) 向指定可执行文件分别传参 | 路径已变或实际转交给另一程序时停止使用旧结论，提示重新定位或复验 |
| Windows 应用包 | 点选 Codex 后查询[当前用户的包](https://learn.microsoft.com/en-us/windows/win32/api/appmodel/nf-appmodel-getpackagesbypackagefamily)，核对实际桌面入口。将已注册的[执行别名](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/desktop-to-uwp-extensions)与[按应用 ID 激活](https://learn.microsoft.com/en-us/windows/win32/api/shobjidl_core/nf-shobjidl_core-iapplicationactivationmanager-activateapplication)分开测 | 激活接口有参数串，无独立环境块。别名缺失、被禁用或只唤醒旧实例时，不换另一入口重试。只验证过普通启动时只开放沿用原设置 |
| macOS 应用包 | 按路径和包标识核对，用 NSWorkspace 对新实例分别试[启动参数](https://developer.apple.com/documentation/appkit/nsworkspace/openconfiguration/arguments)和[环境](https://developer.apple.com/documentation/appkit/nsworkspace/openconfiguration/environment) | 已有宿主先提示手动退出。返回实例与预期不符时显示转交待确认，不强制开第二份资料或实例 |

**为什么需要第二组实验。** [Electron 的代理开关](https://www.electronjs.org/docs/latest/api/command-line-switches#--proxy-serveraddressport)有明确的协议范围。Codex 的开源 [WebSocket 客户端](https://github.com/openai/codex/blob/main/codex-rs/websocket-client/src/dialer.rs)和[测试](https://github.com/openai/codex/blob/main/codex-rs/websocket-client/src/dialer_tests.rs)另有读取代理环境变量的逻辑。打包客户端是否采用该实现、环境能否到达实际服务进程，均待验证。[OpenAI 网络说明](https://help.openai.com/en/articles/9247338-network-recommendations-for-chatgpt-errors-on-web-and-apps)也提示需要关注流式连接。

### Discord 只验证消息场景

[Windows 环境变量拆分实测](compatibility.md#discord-win-env)将 1.0.9275 的候选配置收敛到启动参数 `--proxy-server` 和本次进程的 `ALL_PROXY`。只给其中一项时，观察到的代理连接分属不同进程。该方案属于下方实验④的后续变体，尚未计入 A6。

[Discord 官方排错指南](https://support.discord.com/hc/en-us/articles/115001239472-Troubleshooting-Console-Log-Errors)明确建议关闭代理。因此即使个别版本通过，也标注为「实验兼容」。记录版本、渠道、实际启动入口、是否转交和重连结果。若同步走 B、重连走 A，则两项分别记录，完整消息场景未通过。[语音涉及 UDP](https://support.discord.com/hc/en-us/articles/115001310031-Voice-Connection-Errors)，不纳入 HTTP 入口的验证结论。

<a id="experiment"></a>

## 最小实验与决策

**先做手工对照，暂不安装新依赖。** 采用[双入口实验](compatibility.md#ab-test)，A 为测试环境原有的入口，B 为选定入口。另在原本关闭系统代理的环境取独立基线。每次完全退出目标及其已知后台实例，使用同一版本、账户及操作，每次只改变一项条件。

| 试验 | 当次唯一变化 | 继续条件 |
| --- | --- | --- |
| ① 手动启动与沿用原设置 | 对照用户通常的启动方式，不增添任何代理设置 | 目标操作和对照应用均符合各自手动基线。若基线已不稳定，先排查测试环境 |
| ② 只加启动参数 | 只传 `--proxy-server=http://127.0.0.1:端口`，保留原环境 | 若完整操作仅走 B，优先采用该方式。记录是否有既存环境设置影响结论 |
| ③ 只改新进程环境 | 仅在支持独立环境的入口，另测本次子进程的 `HTTP_PROXY` 与 `HTTPS_PROXY`，不加开关 | 仅用于找出哪部分请求读取环境。检查环境继承范围、已有例外和同宿主的其他功能 |
| ④ 两者组合 | 只在前两项各自覆盖部分请求且能隔离时测试 | 如必须组合才能通过，单独评审影响范围、预览文案和撤销边界。未评审前保留为实验记录 |

③ 和 ④ 只在隔离测试中评估，不加入 0.1 默认启动逻辑。禁止改写父进程、用户或系统的环境，禁止写客户端配置、覆写现有例外或自动换路。环境可能传给工具子进程，范围不清时停止。Windows 的[进程创建接口](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-createprocessw)提供独立环境块，应用包的转交路径仍需单测。

**如何判定。** 按[业务取证步骤](compatibility.md#evidence)对照应用结果、目标进程连接和两个入口的记录。只有指定操作完整成功、目标请求只到 B 且对照应用不变时才通过。排除探测连接、缓存和旧会话。只见 B 上有连接，无法排除其他路径时记待测。只保留结果摘要，不收集消息、提示词、响应正文或授权信息。

- **有一款仅靠②就能通过**　将该平台、入口和版本加入开发验证范围，先实现这一条从选择到诊断的路径。经产品内复验后才更新兼容矩阵。只有③或④成功时记录为研究结果，A6 仍未完成。
- **仅部分通过**　逐项列明范围。无法确认模型请求、重连或共享宿主影响时，不给整个应用显示「代理已生效」。
- **两款都未通过**　保留沿用原设置和失败原因。该平台的 A6 仍未完成。受控程序或可选应用通过不能代替首批应用。单独评审是否值得扩大启动适配范围，不在后台启用系统接管。

<a id="reuse"></a>

## 开源复用清单

| 能力 | 首选与复用方式 | 需要自己完成的部分 |
| --- | --- | --- |
| 桌面和表单 | 沿用 [Tauri 2、Vue、TypeScript、Lucide](../apps/desktop/package.json)、系统控件和现有组件测试 | 表单状态、应用能力提示、错误恢复与可访问性。首版无需引入完整 UI 框架 |
| 应用选择 | 优先验证 [Tauri Dialog 的 Rust 接口](https://docs.rs/tauri-plugin-dialog/latest/tauri_plugin_dialog/struct.FileDialogBuilder.html)，用异步单选。若 macOS 无法正确选择包，改用 [NSOpenPanel](https://developer.apple.com/documentation/appkit/nsopenpanel) 和[文件包选项](https://developer.apple.com/documentation/appkit/nssavepanel/treatsfilepackagesasdirectories) | 原生层持有选择结果，复核来源与身份。普通文件选择与已注册应用入口独立，不扫描全部安装目录 |
| Windows 实例与启动 | 用 [windows-rs](https://github.com/microsoft/windows-rs) 的 [进程快照](https://learn.microsoft.com/en-us/windows/win32/api/tlhelp32/nf-tlhelp32-createtoolhelp32snapshot)筛候选，再核对[路径](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-queryfullprocessimagenamew)和[创建时间](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocesstimes)。普通程序交 Rust 标准库启动 | 同名不同路径、PID 复用、应用包和转交单测。快照失败或相关候选无法读取时返回未知 |
| macOS 实例与启动 | 用 [objc2-app-kit](https://docs.rs/objc2-app-kit/latest/src/objc2_app_kit/generated/NSWorkspace.rs.html) 对接 [NSRunningApplication](https://developer.apple.com/documentation/appkit/nsrunningapplication) 和 NSWorkspace | 按包标识找候选，复核路径、返回实例及可用的启动时间。无法由应用列表确认的辅助进程单列 |
| 代理与预检 | 沿用 [lapra-core](../crates/lapra-core/src/lib.rs)、[单次 TCP 探测](../apps/desktop/src-tauri/src/probe.rs)和用户已有的 [Mihomo HTTP 或 mixed 入口](https://wiki.metacubex.one/en/config/inbound/port/) | 版本对应的启动计划、已有参数冲突、探测与业务证据区分。无需内置代理内核或读取控制器密钥 |
| 连接归属 | Windows 按需试 [GetExtendedTcpTable](https://learn.microsoft.com/en-us/windows/win32/api/iphlpapi/nf-iphlpapi-getextendedtcptable) 的 TCP 所属 PID 表。macOS 先允许此项不可用 | 只保留已核对进程及其确定归属的辅助进程到回环入口的连接，排除启动器自己的探测。表中无记录可能是连接已结束 |
| 测试与分发 | 复用 [Vitest 与组件测试](../apps/desktop/src/App.test.ts)、[原生窗口测试](../apps/desktop/src-tauri/tests/native_smoke.rs)和[双端 CI](../.github/workflows/desktop.yml) | 可控测试应用只回报本次测试编号、实例标识、规范化代理参数与收到次数，核对预览和实际端口。客户端业务与发布构建性能仍需实机证据 |

**依赖成本。** [锁文件](../Cargo.lock)已有 `windows` 0.62.2、`objc2-app-kit` 0.3.2 和 `serde`，目前是传递依赖。后续直接使用时，按平台显式声明并只开启所需功能。先比较 Dialog 插件与已有平台绑定的增量，再确定取舍。用 [cargo tree](https://doc.rust-lang.org/cargo/commands/cargo-tree.html) 查重复依赖与功能合并，按同一发布构建比较安装体积、启动、空闲和单次检查成本。

**许可与维护。** [Tauri 插件](https://github.com/tauri-apps/plugins-workspace/blob/v2/Cargo.toml)和 [windows-rs](https://github.com/microsoft/windows-rs)提供 MIT 或 Apache-2.0 选项，[objc2](https://github.com/madsmtm/objc2/blob/main/Cargo.toml)另有 Zlib 选项。以最终锁定版本及其传递依赖为准，评估用 [cargo-deny](https://github.com/EmbarkStudios/cargo-deny)检查许可证、[cargo-about](https://github.com/EmbarkStudios/cargo-about)生成声明，再按[发行清单](credits.md)人工核对。工具仅用于构建检查。代码参考与随包分发分别登记。

## 哪些暂缓，为什么

- **进程与连接库。** [sysinfo](https://docs.rs/sysinfo/latest/sysinfo/struct.Process.html)留到 0.2 的 CPU、内存和多进程采样对照。[netstat2](https://github.com/ohadravid/netstat2-rs)可做双端实验对照，但按协议和地址族枚举，macOS 实现依赖 Apple 标注为[私有接口](https://github.com/apple-oss-distributions/xnu/blob/main/libsyscall/wrappers/libproc/libproc.h#L38-L41)的进程信息接口。首版不把它作为判断能否启动的前提。
- **现成代理启动器。** [codex-proxy-launcher](https://github.com/lucidopcode/codex-proxy-launcher) 的商店版路径会临时改用户环境，[discord-proxy](https://github.com/Latias94/discord-proxy)涉及客户端目录改动。借鉴其安装渠道和失败场景，不打包或运行这些工具。
- **后续能力。** 托盘、数据库、图表、扩展与 AI 采用[分阶段选型](research.md#later-oss)，均不进入 0.1 启动路径。

## 从 10808 应用启动台保留的经验

旧版的 `ProxyAppPicker.cs`、`Launcher10808.processes.cs` 和 `Launcher10808.test.cs` 提供了三组可移植用例。将它们转成独立验收场景，发布构建不依赖旧项目目录或程序。

1. **入口与版本。** 模拟应用包执行别名失效、同名安装副本和 Discord 更新后路径迁移。执行前重新确认来源，不能简单选名称相同或版本最高的文件。
2. **归属与隔离。** 同时打开共享宿主与独立 CLI，验证只报告有证据关联的进程。启动失败、用户取消和连续启动两个应用后分别对照父进程及另一应用的环境。
3. **移植边界。** 保留重试、缺失数据和避免误认的判断思路。去掉固定端口、固定安装路径和启动器全局环境变更。涉及实际联网的判断一律重新做双端实验。

预览版 5 的 [10808 预设和旧版日汇总](interaction-design.md#transfer)供本机试用。预设只补充缺少的设置，旧版流量和质量分别归档。托盘补开、设置恢复和历史核对按[替换清单](product-plan.md#replacement)另行验收，不改变 0.1 的双端业务证据要求。
