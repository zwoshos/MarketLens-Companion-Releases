# Code Signing Policy (proposed)

Status: SignPath Foundation approval has not been obtained. The proposed service is free code signing provided by SignPath.io, certificate by SignPath Foundation, subject to their acceptance and conditions. See https://signpath.org/terms and https://docs.signpath.io/trusted-build-systems/github .

The intended policy is that only binaries built automatically from the reviewed source of the public MarketLens Companion GitHub repository may be submitted. Release approval is manual. All maintainers must use MFA. External pull requests must be reviewed before merging; signing credentials must not be accessible in untrusted pull-request builds. The maintainers must identify actual authors, reviewers and approvers (link to the real repository permission groups) before applying. Do not claim a signed release until the exact artifact has been returned by the approved signing pipeline and Authenticode verification passes. See [Privacy Policy](PRIVACY.md).
