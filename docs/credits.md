# Artwork and third-party notices

LapraShift's source code uses the [MIT license](../LICENSE). The Windows portable package includes this notice as `credits.txt` and the license as `LICENSE`. Relative links in this document refer to the source repository.

## Artwork

[Pory Atlas](https://github.com/poryatlas/poryatlas/blob/faef3e520bc75c57fa13937e981eac817a015389/docs/ARTWORK.md#laprashift) adapted the silhouettes of Lapras and its trainer from [LapraShift's original icon](https://github.com/poryatlas/laprashift/blob/bea0c82d1f70e498ccd68081ea307c903e2c1eea/apps/desktop/src-tauri/icon.svg). At 34 px in the app sidebar, the [standard SVG](../apps/desktop/src-tauri/icon.svg) keeps the trainer visible alongside Lapras's curled ear and long neck.

Both READMEs use a [compressed WebP banner](assets/laprashift-banner.webp) made from the [Pory Atlas PNG](https://github.com/poryatlas/poryatlas/blob/fd65c8c0832ef86fd9b7f7397616969817ee696d/assets/banners/lapra.png). The WebP keeps the full 2172 × 724 composition. To reproduce it, use sharp 0.34.5 with `.webp({ quality: 85, effort: 6, smartSubsample: true })`. The [artwork catalog](https://github.com/poryatlas/poryatlas/blob/fd65c8c0832ef86fd9b7f7397616969817ee696d/docs/ARTWORK.md#credits) describes the generated background, vector foreground, lettering and seal.

The [original banner](https://github.com/poryatlas/laprashift/blob/bea0c82d1f70e498ccd68081ea307c903e2c1eea/docs/assets/laprashift-banner.png) remains in the project history. The [0.0.1 development preview](research.md#界面演进) and [design mockups in 0.3.0-preview.6](interaction-design.md) show the earlier icon.

To rebuild the [platform icons](../apps/desktop/src-tauri/icons), export the three SVGs from the linked catalogue with transparent backgrounds.

- **Windows ICO** — Use the micro artwork at 16, 24 and 32 px, the standard artwork at 48 and 64 px, and the detailed artwork at 256 px. The [tray](../apps/desktop/src-tauri/src/tray.rs) shares the window icon. The [NSIS installer and uninstaller](../apps/desktop/src-tauri/tauri.conf.json) use the same ICO.
- **macOS ICNS** — Use the micro artwork at 16 and 32 points and the detailed artwork at 128, 256 and 512 points. Include both 1× and 2× for each size. The 32-point 2× image uses the micro SVG at 64 px.
- **PNG** — Export the detailed artwork at 512 × 512 px in RGBA.

The banner and icons are Pokémon fan art. LapraShift is an independent community project and has no affiliation with the Pokémon rights holders. Attribution does not imply authorization. The MIT license for the code grants no rights to third-party characters or trademarks.

Before distributing binaries, including preview builds, confirm the permitted use of the artwork or replace it with original assets. Check the banner, in-app mark, platform icons and screenshots together.

The [Windows 0.4 artwork inventory](reviews/0.4.0-artwork.md) covers both Windows executables, the README banner and historical screenshots. After building the frontend and staging both executables, run `node tools/check-windows-icons.mjs <portable-directory>` from the matching source tree. The check looks for the current ICO frames in each binary and the built SVG filename in the launcher. Review the actual designs and their provenance separately.

## Windows portable package

The frontend build and portable directory both include the original notices for [Vue](../apps/desktop/public/vue-LICENSE.txt), the [Tauri JavaScript API](../apps/desktop/public/tauri-api-LICENSE.txt) and [Lucide icons](../apps/desktop/public/lucide-LICENSE.txt). The desktop app uses rusqlite with SQLite bundled by libsqlite3-sys for local traffic history.

`THIRD-PARTY.txt` lists the npm modules Vite included in its output, two build tools that inject JavaScript helpers, Windows Rust dependencies before linker optimization, and additional build dependencies and procedural macros. It includes available license texts, the bundled SQLite notice, Rust standard library acknowledgements and the MinGW-w64 runtime notice. The Rust library's attribution file retains its original HTML formatting.

Five crate archives omit standalone license files. For alloc-stdlib, compare the BSD-3-Clause text from the same repository's alloc-no-stdlib crate. For selectors, see the MPL-2.0 reference in its source and the full text under cssparser.

The [webview2-rs notice](../tools/notices/webview2-rs.txt) matches both the [COM and sys revision](https://github.com/wravery/webview2-rs/blob/edc2caf886175ccaebe86078c9cfe1ae2a187328/LICENSE) and the [macros revision](https://github.com/wravery/webview2-rs/blob/dffa41a8a46d3f5565eefbff2de57d38d399f158/LICENSE). The x64 loader matches the DLL in [Microsoft.Web.WebView2 1.0.3800.47](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47). The portable package includes its [SDK notice](https://www.nuget.org/packages/Microsoft.Web.WebView2/1.0.3800.47/License) from the NuGet package, with whitespace normalized. Review the sources again on upgrades.

## Reproducing the notices

Run the [notice tool](../tools/windows-notices.mjs) from the repository root after building the desktop frontend and the Windows x64 GNU release with `custom-protocol`. Use the same installed npm dependencies, Cargo cache and Rust toolchain as the build. The tool reads the MinGW notice from `target/local-tools/w64devkit/COPYING.MinGW-w64-runtime.txt` by default. Set `MINGW_RUNTIME_NOTICE` to the matching file if the build used a different location.

Stage `WebView2Loader.dll` in the portable directory first. Replace `<portable-directory>` with that directory in both commands.

```sh
node tools/windows-notices.mjs --write <portable-directory>
node tools/windows-notices.mjs --check <portable-directory>
```

The first command writes the six notice files. The second checks their exact contents. Both compare a fresh in-memory Vite build against `apps/desktop/dist`, verify the frontend notices and check the loader against the x64 DLL in the locked crate. Neither command verifies artwork permissions, upstream terms or the executable files.

[Research references](research.md) describe the projects that informed the design. LapraShift does not bundle a proxy server, a routing driver, or any code from ProxyBridge or Clash Verge Rev.
