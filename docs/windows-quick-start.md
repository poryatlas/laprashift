# Try LapraShift on Windows x64

Use these steps if you already have the unsigned portable preview package and the WebView2 Runtime. If you don't have the package, [run from source](../README.md#run-from-source).

1. Extract the entire package to a local folder your regular Windows account can write to. Keep `LapraShift.exe` and `WebView2Loader.dll` in the same folder.
2. Open `LapraShift.exe`. From the home page, open **启动与检查** (Launch and check) and select **内置验证程序** (built-in verifier).
3. Leave **沿用原设置** (keep existing settings) selected and click **仅本次启动** (launch once).
4. Look for **验证程序已收到预览中的参数** in the results. This means the verifier received the launch arguments shown in the preview.

This check needs no proxy, sign-in or administrator privileges. It saves no launch preference.

[完整中文试用说明](windows-preview.md#开始试用)
