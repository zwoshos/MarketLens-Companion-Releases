# Code Signing Policy

The current Windows release is unsigned. The project intends to use free code signing provided by SignPath.io, with a certificate from the SignPath Foundation, if the Foundation accepts its application. [SignPath Foundation terms](https://signpath.org/terms)

## Roles

The project maintainer serves as author, reviewer of external contributions, and approver of signing requests. Maintainers must use multi-factor authentication on GitHub and SignPath. [zwoshos](https://github.com/zwoshos)

## Release approval

Only artifacts built by GitHub Actions from reviewed source in the public release repository may be submitted for signing. The maintainer reviews external contributions before merging them and manually approves each signing request. Signing credentials are restricted to trusted release workflows. The returned artifact must pass Authenticode verification before it is published as signed. [Public release repository](https://github.com/zwoshos/MarketLens-Companion-Releases)

The privacy policy explains the Companion's network requests and use of local data. [Privacy Policy](PRIVACY.md)
