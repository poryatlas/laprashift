# 开源参考与界面设计

[路线图](../ROADMAP.md) · [界面与交互设计](interaction-design.md) · [架构](architecture.md) · [验收用例](compatibility.md)

## 从实际任务出发

用户已经启动了 Mihomo，希望指定一个应用使用本机端口，同时让其他应用保留原设置。第一屏应先回答“哪一个应用、用哪个入口、什么时候生效”。订阅管理、节点测速和 TUN 控制都由已有代理工具承担。

| 参考 | 可借鉴的做法 | LapraShift 的选择 |
| --- | --- | --- |
| [ProxyBridge Windows 指南](https://proxybridge.interceptsuite.com/docs/configuration-windows/) | 从运行列表或文件选择程序，连接记录展示进程归属 | 先做文件选择，再补运行列表。展示程序身份，并单独展示连接证据 |
| [ProxyBridge macOS 指南](https://proxybridge.interceptsuite.com/docs/configuration-macos/) | 选择应用包，结合包标识、路径及辅助进程。系统扩展需要用户批准 | 保留应用包语义。首版只走普通用户启动流程，无法保证影响正在运行的应用 |
| [Clash Verge Rev](https://github.com/clash-verge-rev/clash-verge-rev#readme) 与[发布记录](https://github.com/clash-verge-rev/clash-verge-rev/releases/tag/v2.6.0) | 区分稳定和开发渠道，按平台追踪修复 | PR 构建只做验证。发布时按系统列出已测版本、权限和已知问题 |
| [Mihomo 入站端口](https://wiki.metacubex.one/en/config/inbound/port/) | HTTP 和 mixed 入口都可以接收 HTTP 代理请求 | 首个适配器固定使用 HTTP 语义。端口由用户输入，不读取控制器配置 |
| [Chromium 网络参数](https://www.chromium.org/developers/design-documents/network-settings/) | 可以显式指定代理，也可以强制直连 | 沿用原设置时不加代理参数。强制直连是独立能力，当前未提供 |

### 为什么仍然值得做

ProxyBridge 更适合需要按进程处理流量、应用又不支持代理参数的场景。LapraShift 优先服务已经运行本机代理、希望以普通用户身份管理少数应用启动方式的人。优势来自更小的权限范围和清楚的生效时机，代价是兼容性取决于目标应用。若两个工具同时管理同一应用，必须重新核对入口，不能假设后设置的规则覆盖了前者。

## 工程与前端选型

0.1 的优先顺序、可直接使用的组件、客户端限制和验证办法见[单次启动可行性分析](alpha-feasibility.md)。这里保留后续阶段的备选项，尚未安装或确定引入。

| 方案 | 结论 |
| --- | --- |
| [Tauri 2 与 Vite](https://v2.tauri.app/start/frontend/vite/) | 采用。Vue 3 和 TypeScript 负责交互，Rust 处理平台能力。双端分别验证系统 WebView 的行为，资源开销留给基准测试回答。 |
| [Lucide Vue](https://lucide.dev/guide/vue/getting-started) | 采用。按名称导入少量图标，文字保留操作含义。 |
| [Reka UI](https://reka-ui.com/docs/overview/introduction) | 候选。出现应用选择框、弹窗或菜单时优先评估它的键盘导航和焦点管理。原型单选框和数字输入使用原生控件。 |
| [shadcn-vue](https://github.com/unovue/shadcn-vue) | 参考组合方式和小组件边界。引入前要确认团队愿意维护复制到仓库的组件代码与样式。 |
| [Naive UI](https://github.com/tusen-ai/naive-ui) | 备选。若规则表需要复杂筛选或虚拟滚动，先用真实数据量做对照，再决定是否采用完整组件体系。 |

只在出现明确交互问题时增加前端依赖。对候选方案使用相同测试，记录打包增量、首屏时间、1000 条规则的过滤耗时、焦点回退和深色模式表现。

<a id="later-oss"></a>

## 后续阶段的开源复用

| 阶段 | 优先验证 | 引入条件 |
| --- | --- | --- |
| 0.2 常驻与设置 | [Tauri 托盘](https://v2.tauri.app/learn/system-tray/)、[单实例插件](https://v2.tauri.app/plugin/single-instance/)、[Store](https://v2.tauri.app/plugin/store/) | 单实例只管 LapraShift。测收起后内存、唤回、草稿、配置损坏与迁移。未保存草稿不写入 Store，不接自启动插件 |
| 0.2 资源监控 | [sysinfo](https://docs.rs/sysinfo/latest/sysinfo/) 与已有原生实现对照 | 同一组应用测试路径缺失、PID 复用、CPU 采样间隔、查询增量与暂停后开销。无法确认归属的样本留空 |
| 0.3 历史与趋势 | [rusqlite](https://docs.rs/rusqlite/latest/rusqlite/) 管理本地 SQLite，[uPlot](https://github.com/leeoniya/uPlot) 按需绘制时序图 | 历史关闭时不开库写入。验证断点、保留期、清空与批量写入。图表用相同缺测数据对照渲染成本，另提供文字摘要 |
| Chrome 专项 | [WXT](https://github.com/wxt-dev/wxt) 构建扩展，[浏览器代理 API](https://developer.chrome.com/docs/extensions/reference/api/proxy) 与[标签管理](chrome.md)分开授权 | 先核对同资料多窗口影响，切换入口不得要求标签读取权限。扩展框架不改变浏览器代理作用范围 |
| AI 专项 | [Pi CLI 的 RPC 接口](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/rpc.md) 或[自定义兼容 API](ai-services.md) | 验证按需唤起、模型选择、接收地址、取消和资源释放。共用一个全局模型，两个任务单独核对输入 |

## 界面演进

![开发预览的代理选择与启动参数](assets/desktop-preview.png)

上图来自浏览器中的桌面接口模拟，展示默认布局。实际桌面命令由 Rust 执行。

1. **当前原型**　用两项单选明确“沿用原设置”和“指定本机代理”。输入错误时就地提示。检测由用户触发，切换端口后旧结果失效。
2. **0.1 单次启动**　先选应用和代理方式，再启动。应用名旁显示来源和实例状态，结果页可查看本次诊断。详细路径、启动参数和兼容范围按需展开。
3. **0.2 日常使用**　启动台并列显示“下次启动”和“当前连接”，支持搜索、编辑本机代理、按需打开实时监控。保存新设置不会重启应用。LapraShift 由用户手动启动，不注册开机或登录启动项。关闭窗口默认收起，单击 Windows 托盘或 macOS 菜单栏图标可唤回原页面。
4. **0.3 持续记录**　流量历史和远端质量独立启用。事件记录串联启动、故障与恢复。托盘与菜单栏沿用主窗口的启动检查和采集状态。

### 从 10808 应用启动台借鉴的设计

旧版把实时资源、流量历史和远端质量分开，适合保留这种操作边界。LapraShift 支持多个入口，检查时需要同时说明保存的选择、实际观察到的端口及采样时间。共享进程只显示能确认的范围，无法归属的样本不能计作零用量。

旧版的离线实验每两秒采样一次。在 100 条各持续 100 毫秒、各下载 1 KiB 的模拟短连接中，内核计到 100 KiB，能归属到应用的仅有 5 KiB。这个案例说明短连接可能漏计，不能用它估算真实环境的漏计比例。设计中将应用用量标为估算，并分别显示内核、应用和资源的采样覆盖情况。

仓库横幅保留靛蓝、纸色和朱印。[图标](credits.md#artwork)中的朱红色太阳和训练家帽子是固定的品牌元素，不随应用状态变化。应用窗口用靛蓝强调选择，用朱色配合文字和符号提示需要注意的状态。成功、失败与未知同时使用文字和符号。键盘操作、200% 缩放、深色模式、Windows 高对比度、VoiceOver 和 Narrator 均进入发布前检查。
