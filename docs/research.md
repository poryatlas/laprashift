# 开源参考与界面设计

[路线图](../ROADMAP.md) · [架构](architecture.md) · [验收用例](compatibility.md)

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

| 方案 | 结论 |
| --- | --- |
| [Tauri 2 与 Vite](https://v2.tauri.app/start/frontend/vite/) | 采用。Vue 3 和 TypeScript 负责交互，Rust 处理平台能力。双端分别验证系统 WebView 的行为，资源开销留给基准测试回答。 |
| [Lucide Vue](https://lucide.dev/guide/vue/getting-started) | 采用。按名称导入少量图标，文字保留操作含义。 |
| [Reka UI](https://reka-ui.com/docs/overview/introduction) | 候选。出现应用选择框、弹窗或菜单时优先评估它的键盘导航和焦点管理。原型单选框和数字输入使用原生控件。 |
| [shadcn-vue](https://github.com/unovue/shadcn-vue) | 参考组合方式和小组件边界。引入前要确认团队愿意维护复制到仓库的组件代码与样式。 |
| [Naive UI](https://github.com/tusen-ai/naive-ui) | 备选。若规则表需要复杂筛选或虚拟滚动，先用真实数据量做对照，再决定是否采用完整组件体系。 |

只在出现明确交互问题时增加前端依赖。对候选方案使用相同测试，记录打包增量、首屏时间、1000 条规则的过滤耗时、焦点回退和深色模式表现。

## 界面演进

![开发预览的代理选择与启动参数](assets/desktop-preview.png)

上图来自浏览器中的桌面接口模拟，展示默认布局。实际桌面命令由 Rust 执行。

1. **当前原型**　用两项单选明确“沿用原设置”和“指定本机代理”。输入错误时就地提示。检测由用户触发，切换端口后旧结果失效。
2. **首个 Alpha**　把应用选择放到代理设置上方。应用名旁显示来源和实例状态，主操作为启动。启动参数放进可展开的详情，避免开发信息挤占日常操作。
3. **多应用版本**　主视图改为可搜索的应用列表。每行展示应用名、保存的代理、当前实例和启动动作。详细路径、兼容性限制、连接证据放入详情区。
4. **快捷入口**　Windows 托盘和 macOS 菜单栏复用最近列表逻辑。原生菜单遵循平台习惯，主窗口保留相同术语。

仓库横幅保留靛蓝、纸色和朱印。应用窗口用靛蓝强调选择，朱色只提示需要注意的状态。成功、失败与未知同时使用文字和符号。键盘操作、200% 缩放、深色模式、Windows 高对比度、VoiceOver 和 Narrator 均进入发布前检查。
