# MarketLens Companion

[Deutsch](#deutsch) · [Build from source](#build-from-source)

MarketLens Companion is an optional Windows app for the MarketLens addon. It provides regularly refreshed auction house data for selected markets in World of Warcraft Retail and Forever.

- **Retail** supports region-wide commodity markets and connected realm groups.
- **Forever** offers markets by ruleset and auction house. The app lists the rulesets as Normal, PvP, RP, and RP-PvP.

Companion downloads and verifies the data packages, then installs them as `MarketLens_Data` in the AddOns folder of the selected WoW installation. The dashboard shows how up to date the installed data is. To see the data in-game, use the MarketLens addon for your WoW version.

## Install and use

The Microsoft Store handles installation and app updates. [Get MarketLens Companion](https://apps.microsoft.com/detail/9MWD2LM8GGR3).

Choose Retail, Forever, or both in the setup wizard. Select your local game folders and the markets you want to follow. Use MarketLens Retail 2.0.1 or later for Retail data. You can set automatic data refresh intervals independently for the two games. Setup defaults to five-minute checks. Windows autostart and notifications are optional. Use `/reload` in WoW to load updated data.

To uninstall Companion, quit it from the tray and use Windows Settings. To clear exported data, close WoW and remove `Interface/AddOns/MarketLens_Data` from the relevant game directory.

## Deutsch

MarketLens Companion ist eine optionale Windows-App für das WoW-Addon MarketLens. Sie versorgt das Addon mit regelmäßig aktualisierten Auktionshausdaten für ausgewählte Märkte in World of Warcraft Retail und Forever.

- **Retail** unterstützt regionsweite Warenmärkte und Realmverbünde.
- **Forever** bietet Märkte nach Regelsatz und Auktionshaus. Die Regelsätze heißen in der App Normal, PvP, RP und RP-PvP.

Der Companion lädt und prüft die Datenpakete und installiert sie als `MarketLens_Data` im AddOns-Ordner der ausgewählten WoW-Installation. Im Dashboard siehst du, wie aktuell die installierten Daten sind. Für die Anzeige im Spiel brauchst du das MarketLens-Addon für deine WoW-Version. Für Retail-Daten benötigst du MarketLens Retail ab Version 2.0.1.

Der Microsoft Store übernimmt Installation und App-Updates. [MarketLens Companion herunterladen](https://apps.microsoft.com/detail/9MWD2LM8GGR3).

Im Einrichtungsassistenten wählst du die Spielversionen, ihre Installationsordner und die gewünschten Märkte aus. Das Abrufintervall lässt sich für Retail und Forever getrennt einstellen. Voreingestellt sind fünf Minuten. Windows-Autostart und Benachrichtigungen sind optional. Mit `/reload` lädst du im Spiel den aktuellen Datenstand.

Zum Deinstallieren beendest du den Companion über das Symbol im Infobereich und entfernst ihn in den Windows-Einstellungen. Falls du auch die exportierten Daten löschen möchtest, beende WoW und entferne `Interface/AddOns/MarketLens_Data` aus dem jeweiligen Spielordner.

## Build from source

Use the source tag for the desired version. Build on Windows x64 with Node 22.22.0, Rust 1.95.0, Visual Studio C++ Build Tools, a Windows SDK and WebView2.

```powershell
npm ci
npm test
npm run tauri -- build --ci --no-bundle -- --locked
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

The build produces `src-tauri/target/release/marketlens-companion.exe`. To reproduce the unsigned MSIX packaging from that executable, run the packaging script with PowerShell 7 from the repository root.

```powershell
./release/msix/package.ps1 -OutputDirectory dist/msix
```

[Privacy policy](PRIVACY.md) · [Security policy](SECURITY.md) · [Code signing policy](CODE_SIGNING_POLICY.md) · [License](LICENSE)
