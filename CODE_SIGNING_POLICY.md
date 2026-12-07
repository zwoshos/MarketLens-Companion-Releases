# Code Signing Policy

The Microsoft Store signs MarketLens Companion's MSIX packages with a Microsoft certificate after certification and delivers the signed packages and updates. [Microsoft Store code signing](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/code-signing-options)

## Roles

The project maintainer reviews source changes and approves submissions in Partner Center. Maintainers use multi-factor authentication for GitHub and Partner Center.

## Release approval

The maintainer submits MSIX artifacts built by GitHub Actions from reviewed source. The public source snapshot identifies the matching Store build version. The maintainer verifies the package identity and checks the signed Store installation with Smart App Control enabled. [Public source repository](https://github.com/zwoshos/MarketLens-Companion-Releases)

Windows package signing and the service's Ed25519 signatures for market data use separate keys. [Privacy policy](PRIVACY.md) · [Security policy](SECURITY.md)
