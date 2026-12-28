# Artwork and third-party notices

LapraShift's source code uses the repository's [MIT license](../LICENSE).

## Artwork

[Pory Atlas](https://github.com/poryatlas/poryatlas/blob/faef3e520bc75c57fa13937e981eac817a015389/docs/ARTWORK.md#laprashift) adapted the silhouettes of Lapras and its trainer from [LapraShift's original icon](https://github.com/poryatlas/laprashift/blob/bea0c82d1f70e498ccd68081ea307c903e2c1eea/apps/desktop/src-tauri/icon.svg). At 36 px in the app header, the [standard SVG](../apps/desktop/src-tauri/icon.svg) keeps the trainer visible alongside Lapras's curled ear and long neck.

Both READMEs use a [compressed WebP banner](assets/laprashift-banner.webp) made from the [Pory Atlas PNG](https://github.com/poryatlas/poryatlas/blob/fd65c8c0832ef86fd9b7f7397616969817ee696d/assets/banners/lapra.png). The WebP keeps the full 2172 × 724 composition. To reproduce it, use sharp 0.34.5 with `.webp({ quality: 85, effort: 6, smartSubsample: true })`. The [artwork catalog](https://github.com/poryatlas/poryatlas/blob/fd65c8c0832ef86fd9b7f7397616969817ee696d/docs/ARTWORK.md#credits) describes the generated background, vector foreground, lettering and seal.

The [original banner](https://github.com/poryatlas/laprashift/blob/bea0c82d1f70e498ccd68081ea307c903e2c1eea/docs/assets/laprashift-banner.png) remains in the project history. The [0.0.1 development preview](research.md#界面演进) and [design mockups in 0.3.0-preview.6](interaction-design.md) show the earlier icon.

To rebuild the [platform icons](../apps/desktop/src-tauri/icons), export the three SVGs from the linked catalogue with transparent backgrounds.

- **Windows ICO** — Use the micro artwork at 16, 24 and 32 px, the standard artwork at 48 and 64 px, and the detailed artwork at 256 px. The [tray](../apps/desktop/src-tauri/src/tray.rs) shares the window icon. The [NSIS installer and uninstaller](../apps/desktop/src-tauri/tauri.conf.json) use the same ICO.
- **macOS ICNS** — Use the micro artwork at 16 and 32 points and the detailed artwork at 128, 256 and 512 points. Include both 1× and 2× for each size. The 32-point 2× image uses the micro SVG at 64 px.
- **PNG** — Export the detailed artwork at 512 × 512 px in RGBA.

The banner and icons are Pokémon fan art. LapraShift is an independent community project and has no affiliation with the Pokémon rights holders. Attribution does not imply authorization. The MIT license for the code grants no rights to third-party characters or trademarks.

Before distributing binaries, including preview builds, confirm the permitted use of the artwork or replace it with original assets. Check the banner, in-app mark, platform icons and screenshots together.

## Third-party software

The desktop frontend includes [Vue](../apps/desktop/public/vue-LICENSE.txt), the [Tauri JavaScript API](../apps/desktop/public/tauri-api-LICENSE.txt), and [Lucide icons](../apps/desktop/public/lucide-LICENSE.txt). The original notices are copied to the frontend build. Recheck those notices on dependency upgrades. Before distributing binaries, inventory the native dependencies and include their required notices as well.

The Windows preview uses rusqlite and the SQLite source bundled by libsqlite3-sys for local traffic history. The local Windows package includes a native dependency inventory and available license texts in `THIRD-PARTY.txt`.

[Research references](research.md) describe the projects that informed the design. The prototype does not bundle a proxy server, a routing driver, or any code from ProxyBridge or Clash Verge Rev.
