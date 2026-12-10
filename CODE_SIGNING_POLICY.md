# Code Signing & Privacy Policy

## Code Signing Policy

OxideStrap is a free, open-source Windows bootstrapper and launcher for Roblox licensed under the [MIT License](LICENSE).

* **Signing Infrastructure & Status:** OxideStrap builds reproducible Windows release binaries via GitHub-hosted Actions runners (`.github/workflows/release.yml`) and publishes exact SHA-256 digests on every GitHub Release. Pre-release builds (`v0.1.0`–`v0.3.3`) are not yet signed with a publicly trusted third-party Certificate Authority (local builds use a local Authenticode certificate); OxideStrap's CI workflow is pre-configured for publicly trusted code signing once the project grows to qualify for an open-source signing program or commercial certificate.
* **Signed Artifacts:** Official Windows releases cover `OxideStrap-x64.exe`, `OxideStrap-x32.exe`, and `OxideStrap-Installer.exe` (which embeds the signed `x64` and `x32` binaries).
* **Team Roles:**
  * **Committers, Reviewers, and Approvers:** Repository maintainer [`@AndrewPoke1232`](https://github.com/AndrewPoke1232) (MFA enabled on GitHub and SignPath accounts).
* **Integrity & Reproducibility:** Every GitHub Release publishes SHA-256 checksums for all three executables, and OxideStrap's built-in self-updater verifies exact file size and SHA-256 digests before applying any update.

## Privacy Policy

* **No Background Telemetry or Account Collection:** OxideStrap does not collect analytics, usage telemetry, Roblox credentials, authentication cookies, or personal files.
* **Opt-In Crash Reports Only:** Local crash diagnostics are saved on your PC under `%LocalAppData%\OxideStrap\crash_reports\`. Reports are only uploaded to the OxideStrap Crash Inbox when you explicitly click **Send Report to Developers** (or manually enable the opt-in auto-send toggle in Settings). All usernames, local paths, tokens, and cookies are automatically redacted before upload and scrubbed again server-side.
* **Build Metadata for Signing:** When CI signing is active, only public GitHub Actions build provenance metadata (commit SHA, workflow run metadata, and artifact hashes) is sent to SignPath.io — never any end-user data.
