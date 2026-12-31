# Chrome 分组、撤销与资料代理验收

在 Windows 的仓库根目录使用 Node 24 和单独解压的 Chrome for Testing。请仅指定该测试版的可执行文件。

```powershell
$cft = 'C:\Test\chrome-win64\chrome.exe'
$plan = @{ name = 'Rust 学习'; ids = @(1, 2) } | ConvertTo-Json -Compress
if ($PSVersionTable.PSVersion -lt [version]'7.3' -or $PSNativeCommandArgumentPassing -eq 'Legacy') {
  $plan = 'base64:' + [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($plan))
}
node tools/chrome-ai-flow/run.mjs $cft 100 $plan
```

第二项是两个窗口的总标签数，范围为 8 至 500，默认 100。第三项可替换为已校验的模型建议，省略时使用示例值。三张候选页均在 `127.0.0.1` 上，临时编号依次为 1「Rust 所有权与借用」、2「Rust 生命周期指南」、3「周末咖啡食谱」。验收要求将前两页归入同一组。

脚本在临时空白资料中无界面运行。扩展副本预授予标签与分组权限，使用测试服务工作线程、随机回环地址和模拟的本机通信端口。测试通过原有 `createBridge` 发送确认后的 `groupTabs` 和 `restore` 命令，独立回读 Chrome 的组名、成员和另一窗口。另检查跨窗、固定页、页面保护、旧版本命令和已使用的撤销凭据。模型推理、桌面确认界面和本机通信注册需另行验证。

分组验收后，脚本通过 `setProxy` 把临时资料的 HTTP 代理设为第二个随机回环端口。测试扩展请求 `route.laprashift.test`，该域名仅在测试版浏览器内映射至本机回环。代理在故障阶段主动断开请求。浏览器可能重试，期间所有尝试都应到代理。下一次请求应经同一代理成功。显式切为直连后，只有该次请求应直接抵达模拟站点。最后交还控制并与初始设置比较。

查看 `routes` 中的正常、断开、恢复、显式直连次数。每阶段应至少一次且 `wrong` 必须为零。两个服务均不转发请求。测试权限只授予临时扩展副本。这一结果限于测试资料内的合成 HTTP 请求，不能证明外部站点或模型的实际网络路径。

输出 JSON 的 `ms` 分别记录合成页准备、刷新、分组和撤销耗时。以进程退出码 0 且 `ok` 为真判定通过。正常结束时测试扩展关闭自己的窗口，启动器等到进程退出后仅清理本轮临时目录。若进程未退出，启动器超时后保留该目录。请在系统临时目录中按本轮运行时间核对 `LapraShift-cft-*` 文件夹，确认浏览器已退出再清理。

报告仅保留固定检查项、失败阶段、计数和耗时。不会打印临时目录路径、组名、模型建议原文或浏览器错误详情。验收参数可能留在终端历史中，建议只用合成数据。运行 `node --test tools/chrome-ai-flow.test.mjs` 可在不启动浏览器的情况下检查报告脱敏。
