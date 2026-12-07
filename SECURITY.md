# Security Policy

Please use GitHub's private reporting form to send suspected vulnerabilities to the project maintainer. Do not post signing keys, cron keys, database credentials, tokens or private user data in public issues. [Report a vulnerability](https://github.com/zwoshos/MarketLens-Companion-Releases/security/advisories/new)

The application checks signed manifests against an embedded public key and verifies compressed data bytes before processing. HTTPS is restricted to the configured fixed origin. Product profiles and directories are separate. The maintainer submits builds from reviewed source to the Microsoft Store for certification and package signing. The server's data signing key is separate from the Store's package signing key. Report compromised data signing keys immediately so the maintainer can suspend distribution and coordinate a reviewed client key update. [Code signing policy](CODE_SIGNING_POLICY.md)
