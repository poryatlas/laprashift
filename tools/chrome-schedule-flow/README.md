# Chrome 定时整理验收

这项测试用无头 Chrome for Testing、扩展副本、真实的 Native Messaging 桥和 Rust 测试程序跑两轮或四轮整理。只访问本轮在 `127.0.0.1` 上生成的页面。扩展副本预授予标签页和分组权限，测试入口直接调用桥接代码，未覆盖正式安装、权限弹窗或桌面界面。

## 构建与运行

在 Windows 上按[开发环境说明](../../CONTRIBUTING.md#development-setup)准备 Rust、Tauri 和仓库指定的 Node.js。使用 PowerShell 7，确保 `pwsh.exe` 在 PATH 中。另行解压 Windows x64 版 Chrome for Testing，实测版本为 `159.0.8154.112`。从仓库根目录依次运行，构建失败时先处理报错。

```powershell
npm --prefix apps/desktop ci
npm --prefix apps/desktop run build
cargo build --release --locked -p laprashift --features custom-protocol --bin laprashift-chrome
cargo test --release --locked -p laprashift --features custom-protocol --lib --no-run
```

将下例中的浏览器路径和 `$unit` 换成实际路径。`$unit` 取最后一条命令打印的 `src/lib.rs` 测试程序，正式启动器不含该测试。脚本会单独运行[定时整理用例](../../apps/desktop/src-tauri/src/chrome/schedule/acceptance.rs)，无需手动运行忽略的测试。第三个参数指向同一构建的 `release` 目录，需包含 `laprashift-chrome.exe`，如有 `WebView2Loader.dll` 也会一并复制。

```powershell
$chrome = 'C:\Tools\chrome-win64\chrome.exe'
$unit = 'target\release\deps\laprashift-<本次构建哈希>.exe'
$release = Split-Path -Parent (Split-Path -Parent $unit)
node tools/chrome-schedule-flow/run.mjs $chrome $unit $release quick
```

| 末尾参数 | 验收内容 |
| --- | --- |
| `quick`（默认） | 立即触发两轮，首轮分组 5 页，次轮无操作。跳过实际计时。 |
| `realtime` | 每隔 15 分钟执行一轮，需保持系统唤醒约 30 分钟。次轮应仅把 1 个空闲标签列入待确认清单。 |
| `hour` | 每隔 15 分钟执行一轮，共 4 轮。首轮分组 5 页，后续轮次不得重复分组，检查待确认清单及最终窗口状态。 |

通过时可见 `SOAK stopped`，退出码为 0，末行 JSON 的 `code`、`exit` 均为 0，`report.ok` 为 `true`。两窗口共保留 13 个标签，仅目标窗口分组 5 页，历史记录 1 条，无关闭或丢弃。

## 权限、原生重连和代理共存

沿用相同构建和路径，另外支持三种独立测试。每次建立全新资料。若第三个参数目录中有 `chrome-extension` 文件夹，则复制该目录中的扩展，否则复制工作区扩展。

```powershell
node tools/chrome-schedule-flow/run.mjs $chrome $unit $release windows
node tools/chrome-schedule-flow/run.mjs $chrome $unit $release tabs
node tools/chrome-schedule-flow/run.mjs $chrome $unit $release popup
```

`windows` 保留可选权限并验证未授权的标签请求不会打开本机端口。`tabs` 只在临时清单中预授予标签与分组权限。两种模式都使用 [Rust 测试入口](../../apps/desktop/src-tauri/src/chrome/tests/reconnect.rs)、配套原生连接器及扩展的实际桥接逻辑。临时扩展用测试脚本代替弹窗，不能验证首次安装和手动批准权限。

这两种模式还加载只管理代理的第二个测试扩展。在实际写入和回读之间触发接管，随后验证离线清除。合成地址 `route.invalid` 的五个请求依次由本地、对端、本地、对端、对端测试代理响应。两个代理只监听本机，不转发请求。

`popup` 将扩展副本的本机主机名换成本轮随机名称，在无头浏览器的标签中打开 `popup.html`。通过原有表单和后台脚本完成仅窗口连接、桌面断开、面板重载、别名与代理回读、重新连接、一次合成代理请求、主动断开和离线交还。全程不申请标签权限。此流程不覆盖工具栏浮层的关闭时机或系统权限框。

三种模式均需看到 `LINK ready`、`LINK first`、`LINK second`、`LINK stopped`、退出码 0 和 `report.ok` 为真才通过。临时注册保留到第二次握手。

## 窗口、标签和恢复

第二个参数为解压包或工作区的扩展目录。

```powershell
node tools/chrome-schedule-flow/tab-actions.mjs $chrome apps/chrome-extension
```

独立资料中的扩展副本预授予标签页和分组权限，使用内存端口模拟桌面命令。脚本核对真实浏览器中的选择、新窗口、跨窗口移动、固定保护、页面规则、分组撤销、指定保留项去重、关闭后重开、休眠后重载、重复恢复拦截和历史落盘。预期退出码为 0，`report.ok` 为真，共 18 项检查。该脚本不注册原生主机，需搭配上面的重连测试验证原生通信。

## 隔离与排错

脚本只输出已知的 `SOAK` 和 `LINK` 进度、固定检查项、计数及失败阶段。文件路径、浏览器原始异常及原生程序的其他错误输出不会写入验收报告。若报告中有 `failure`，请按对应阶段在本机复查。用 `node --test tools/chrome-schedule-flow/diagnostics.test.mjs` 可单独验证日志脱敏，无需启动浏览器。

脚本在 `%TEMP%\LapraShift-soak-XXXXXX` 中创建独立浏览器资料和测试程序，并在 `HKCU\Software\Google\Chrome\NativeMessagingHosts` 下暂时注册随机名称 `io.github.poryatlas.laprashift.qa_<32 位十六进制串>`。连接并启动计划后即尝试撤销注册，退出时清理本轮子进程和目录。无需更改日常浏览器或已安装的主机。

- 未出现 `SOAK ready` 时，核对测试程序、同批构建的依赖和系统临时目录。未出现 `SOAK armed` 时，检查 Chrome for Testing 路径、扩展加载及当前用户的原生消息注册权限。
- 强制中断可能留下注册项和临时目录。先确认本轮进程已退出、注册项默认值指向该目录的 `host.json` 且名称一致，再用 [registration.ps1](registration.ps1) 的 `remove` 操作传入该目录和完整注册名，最后清理该目录。若校验失败，保留现场检查，切勿按前缀批量删除。
