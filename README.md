# MarketLens Companion

MarketLens Companion installs market data for the MarketLens addons for World of Warcraft Forever and Retail. It validates signed manifests and dataset hashes before writing the data addon for the installation you select.

For Retail, use MarketLens Retail 2.0.1 or later. Available Retail markets include EU commodities and the supported German connected realms.

## Install on Windows

Download the Windows x64 setup program and checksum from [GitHub Releases](https://github.com/zwoshos/MarketLens-Companion-Releases/releases). Close World of Warcraft and any running Companion instance before installing. Choose Forever, Retail or both in the setup wizard, select your live game folder and choose the available markets. In the last step you can change automatic hourly updates, minimized Windows autostart and update notifications. Restart the game to load the installed market data.

## Uninstall

Disable Windows autostart in Companion settings, quit the application from its tray menu and uninstall MarketLens Companion through Windows Settings. If you also want to remove the downloaded market data, close the game and remove only `Interface/AddOns/MarketLens_Data` from the relevant game directory.

## Build from this release

Use the source tag for the desired version. Building requires Windows x64, Node 22.22.0, Rust 1.95.0, Visual Studio C++ Build Tools, a Windows SDK and WebView2. GitHub Actions also provides a manual Windows release build for this source.

```powershell
npm ci
npm test
cargo test --locked --manifest-path src-tauri/Cargo.toml
npm run tauri -- build --ci --no-sign --bundles nsis -- --locked
```

The installer is written to `src-tauri/target/release/bundle/nsis/`.

## Code signing policy

See the [Code signing policy](CODE_SIGNING_POLICY.md) for the applicable signing status and release approval process.

## Privacy, security and license

[Privacy policy](PRIVACY.md) · [Security policy](SECURITY.md) · [License](LICENSE)
