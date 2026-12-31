# Windows Chrome 零扩展方案评估

以 RC.6 为基线。本文保留选型时的建议与实验设计。后续开发版已实现[独立环境](../chrome.md#independent)，实测范围见[启动与代理验收记录](launch-controls.md)。

## 先按用户已有的资料做选择

| 用户的目标 | 最少操作 | 主要代价 |
| --- | --- | --- |
| 只看 Chrome 内存增长、CPU 和进程数 | 直接开始资源采样。RC.6 已支持 | 当前按 Chrome 整体汇总 |
| 给新的工作账号固定使用入口 A | 建一个独立环境，选入口，在新 Chrome 中自行登录一次。以后从启动台或快捷方式打开 | 单独保存登录、书签、扩展与缓存。换入口需重开该环境 |
| 工作、个人同时使用不同入口 | 各自使用一个持久数据目录，可放进同一启动组合 | 同时运行多套浏览器进程，需测额外内存和磁盘占用 |
| 已有日常资料，希望保留现有登录状态并随时切换代理 | 保留可选扩展，连接已有资料。只用代理和窗口不需要标签权限 | 每份资料需要安装和建立连接。同一资料的普通窗口共享代理 |
| 管理已有标签、固定、去重、分组、休眠和恢复 | 在扩展中另外授权标签与分组，操作集中在桌面端 | 授权和连接是两步，退出后要重新连接 |

**推荐默认提供前两种使用路径。** 首页始终能直接查看整体资源。新增独立环境时只问名称和代理入口。不要求用户安装另一套 Chrome、Pi、Node 或调试工具。已有日常账号的用户可以直接选择「连接现有资料」，不必为了使用代理重新迁移账号。

## 扩展如何让桌面端控制 Chrome

用户在桌面端允许连接后，由个人资料内的扩展发起 [Native Messaging](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging) 会话。Chrome 为该连接启动本机中继。连接建立后消息可以双向传递，用户可以留在 LapraShift 中操作。只安装扩展不会开放远程控制入口，也不会使桌面端自动接管其他资料。

以「关闭重复页，保留我选中的一页」为例。

1. [扩展](../../apps/chrome-extension/profile.mjs)在浏览器内比较完整网址。授权后将标题、主机名、标签状态、重复标识等摘要传给桌面端。完整网址和恢复地址保留在扩展侧。
2. [桌面端](../../apps/desktop/src/chromeOrganizer.ts)列出建议和保护项，由用户选择保留页并确认。[原生服务](../../apps/desktop/src-tauri/src/chrome.rs)核对连接与操作范围，[本机中继](../../apps/desktop/src-tauri/src/bin/laprashift-chrome.rs)通过 Windows 命名管道与标准输入输出传递消息，不开放网络监听端口。
3. [扩展](../../apps/chrome-extension/bridge.mjs)在执行前再次读取现场。若页面已经跳转、受保护或状态过期，就拒绝旧操作。通过后调用 Chrome API，返回结果与新状态。

收起至托盘时桌面程序仍可执行已授权的计划。真正退出或断开后，桌面端不能再发新命令，已发出的动作可能完成。代理设置及可选权限可能继续保留，保护规则和历史留在资料内，临时恢复信息失效。详见[Windows 使用说明](../windows-preview.md#chrome-管理中心)。

## 无扩展方案如何工作

### 启动与复用

使用本机已安装的 Chrome。为每个由 LapraShift 创建的环境分配固定标识和独立的 [用户数据目录](https://chromium.googlesource.com/chromium/src/+/HEAD/docs/user_data_dir.md)，启动时传入 `--user-data-dir`。每次复用同一目录，改名和更新启动器均不更换它。仅记录环境标识、显示名称和代理选择，用户始终在 Chrome 内登录，不复制日常浏览器资料。移出启动组合或解除关联时不删除浏览器数据。

Chrome 的[进程单例按用户数据目录区分](https://chromium.googlesource.com/chromium/src/+/HEAD/chrome/browser/process_singleton.h)。一个根目录下新建不同 Profile，或新开两个普通窗口，都不能保证两次启动参数各自生效。首版只管理自己创建的独立目录，日常 Chrome 继续按原方式运行。普通快捷方式打开的日常 Chrome 不会自动使用独立环境的代理。

| 用户操作 | 建议的桌面行为 |
| --- | --- |
| 新建「工作」并选择入口 A | 核验 Chrome 和入口，冷启动时通过 `--proxy-server` 指定所选回环入口。入口不可用时不启动，不配置直连兜底 |
| 再次打开正在运行的「工作」 | 身份可核实时前往已有窗口。只剩后台进程或归属不明时提示，不能把重新提交参数显示为已换代理 |
| 将「工作」从入口 A 改为入口 B | 同时显示当前观测和「下次启动使用入口 B」。等用户正常退出这一环境，再按新选择启动。其他环境保持原状 |
| 只需更换出口节点 | 如果 Clash 已维护固定入口及规则，可在 Clash 中切换节点。LapraShift 不新增转发进程，不接管规则或订阅 |

[Chromium 的手动代理配置](https://chromium.googlesource.com/chromium/src/+/HEAD/net/docs/proxy.md)可为适用的请求指定单个代理。直接启动时还要区分「沿用原设置」和「Chrome 直连」。[扩展设置和组织策略的优先级高于命令行](https://developer.chrome.com/docs/extensions/reference/api/types)。因此启动参数、端口可达和实际路径应分别报告。无扩展时无法仅凭端口断定控制来源。连接到本机代理也不能说明 Clash 最终选了哪个出口，或证明所有协议均未直连。

### 监控与维护成本

- [当前启动器](../../apps/desktop/src-tauri/src/target.rs)把普通 Chrome 归入沿用原设置的应用，并按同路径运行实例拦截重复启动。[设置层](../../apps/desktop/src-tauri/src/settings.rs)也限制同路径重复项。需新增环境标识和运行归属判断，保留其他应用原有的防重复启动保护。
- [Chrome 资源采样](../../apps/desktop/src-tauri/src/chrome_memory.rs)可复用。先提供整体趋势。独立环境按核验过的根进程、创建时间和子进程关系汇总私有工作集及 CPU。启动器重开、浏览器自行重启或子进程归属不清时显示未核实，保留整体读数。不能把渲染进程内存当成某个标签的精确内存。
- [流量统计](../../apps/desktop/src-tauri/src/traffic/meter.rs)只能对能关联到进程的代理连接做估算。同一端口多人共享时不能按端口分账，短连接、直连及无法归属的流量需单列。默认不启动外网探测，不采集网页内容。
- 独立环境增加进程和缓存。现有[监控短测](0.4.0-rc.6-acceptance.md)测量的是 LapraShift 及其 WebView2，无法据此估算 Chrome 扩展、连接器或第二个实例的增量。经常同时使用多个现成资料的用户可能更适合扩展方案。

## CDP 能否替代扩展

Chrome DevTools Protocol 可以枚举、激活、创建和关闭页面，也有部分实验性窗口操作。它适合实验室验收与故障复现。作为日常依赖，存在三项限制。

1. **调试连接有额外条件。** [Chrome 136 起](https://developer.chrome.com/blog/remote-debugging-port)，常规调试端口和管道参数对默认数据目录不生效。[Chrome 144 起介绍的现有会话调试流程](https://developer.chrome.com/blog/chrome-devtools-mcp-debug-your-browser-session)要求用户主动启用并确认调试请求，连接期间有提示。该文档描述 DevTools MCP 的接入流程，未验证 LapraShift 兼容性。
2. **新建临时上下文不等于修改现有资料。** [Target 协议](https://raw.githubusercontent.com/ChromeDevTools/devtools-protocol/master/pdl/domains/Target.pdl)可在创建类似无痕的空上下文时传入实验性代理参数。本次查阅的 [Browser](https://raw.githubusercontent.com/ChromeDevTools/devtools-protocol/master/pdl/domains/Browser.pdl) 和 [Network](https://raw.githubusercontent.com/ChromeDevTools/devtools-protocol/master/pdl/domains/Network.pdl) 接口未提供可依赖的现有持久资料代理热切换能力。固定代理本身用启动参数就能完成。
3. **浏览器管理功能仍有缺口。** 对比 [tabs](https://developer.chrome.com/docs/extensions/reference/api/tabs) 和 [tabGroups](https://developer.chrome.com/docs/extensions/reference/api/tabGroups)，未找到可覆盖原生标签分组、固定、跨窗移动和安全休眠的同等稳定接口。调试会话能操作页面内容，超出基础监控所需范围。再维护一套控制链路还需处理协议变化、断线和状态一致性。

建议产品默认不开调试端口或管道，保留现有扩展处理已登录资料的动态控制。无需为无扩展启动引入 CDP、MCP 或自行维护的代理转发器。

## 写代码前值得做的 Windows 对照实验

只使用可丢弃的新目录、合成网页和本地测试代理，不接入当前 Chrome，不使用任何真实账号。复用同一浏览器版本和页面负载，分开记录以下结果。

| 组别 | 核验方式 | 通过条件 |
| --- | --- | --- |
| 单环境冷启动 | 对比直连、固定代理和代理离线。用本机合成域名与新请求核对落点，避免回环地址默认绕过代理 | 直连和代理各命中预期目标。代理故障时适用的请求失败，未命中直连目标 |
| 双环境并行 | 两个持久目录、两个不同入口。写入不同的合成站点偏好，交错请求，正常退出后重开 | 每次请求命中正确入口，偏好各自保留且不串用，日常窗口不变 |
| 运行中换入口 | 对同一目录重复启动，分别测试有可见窗口、仅后台进程、完全退出 | 在实际切换前不报成功。重开后只影响目标环境，旧窗口不被强退 |
| 监控与成本 | 比较单实例、双实例、两份已连接扩展资料，保持同样的总标签数。分别记录冷启动、空闲与活动期 | 报告私有工作集、CPU、进程数、磁盘增量和连接归属。归属不清不硬分摊，给出选择依据 |

已有 [RC.6 双资料验证](0.4.0-rc.6-acceptance.md)使用扩展设置代理。[开发版验收](launch-controls.md)已用独立测试浏览器完成无扩展单环境、双环境对照，验证运行中预选入口、退出后切换及进程资源归属。仅后台存活场景和相同负载下扩展与独立环境的资源成本对比仍待验证。
