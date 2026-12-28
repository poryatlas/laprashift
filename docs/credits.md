# Artwork and third-party notices

LapraShift's source code uses the repository's [MIT license](../LICENSE).

The [README banner](assets/laprashift-banner.png) and [desktop icon source](../apps/desktop/src-tauri/icon.svg) are concept artwork for the project. The artwork references Lapras and a trainer from Pokémon. LapraShift is an independent community project and has no affiliation with the Pokémon rights holders. The project does not grant rights to third-party characters or trademarks.

Before the first public binary, including preview builds, confirm the permitted use of the artwork or replace it with original assets. Check the banner, in-app mark, [platform icons](../apps/desktop/src-tauri/icons) and screenshots together.

The desktop frontend includes [Vue](../apps/desktop/public/vue-LICENSE.txt), the [Tauri JavaScript API](../apps/desktop/public/tauri-api-LICENSE.txt), and [Lucide icons](../apps/desktop/public/lucide-LICENSE.txt). The original notices are copied to the frontend build. Recheck those notices on dependency upgrades. Before distributing binaries, inventory the native dependencies and include their required notices as well.

The Windows preview uses rusqlite and the SQLite source bundled by libsqlite3-sys for local traffic history. The local Windows package includes a native dependency inventory and available license texts in `THIRD-PARTY.txt`.

[Research references](research.md) describe the projects that informed the design. The prototype does not bundle a proxy server, a routing driver, or any code from ProxyBridge or Clash Verge Rev.
