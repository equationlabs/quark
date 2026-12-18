# Quark — Versioning, Commits & PR-Driven Releases

> [!CAUTION]
> **EXPLICIT USER CONSENT REQUIRED FOR COMMITS & RELEASES**
> AI Agents **MUST NEVER** execute `git commit`, `git push`, `git tag`, `gh pr create`, `gh pr merge`, or `gh release create` without the user's **explicit instruction**. Keep changes in the local working directory until an explicit command is given.

Every release follows the **PR-Driven Release Lifecycle (Trunk-Based with Pull Requests)**. Direct pushes to `main` for releases are prohibited.

## Mandatory 8-Step Release Protocol

1. **Branch Creation:**
   ```bash
   git checkout -b chore/release-vX.Y.Z
   ```
2. **Pre-flight, Version Bump & Changelog:**
   Run `make fmt`, `make check-core` (Docker), and `make check-mac && make test-ui` (macOS host), bump the SemVer workspace version in `Cargo.toml`, sync `README.md` / `ROADMAP.md` / `AGENTS.md`, and update `CHANGELOG.md` following [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).
3. **Commit & Push Branch:**
   ```bash
   git add .
   git commit -m "chore(release): prepare release vX.Y.Z"
   git push -u origin chore/release-vX.Y.Z
   ```
4. **Create Pull Request:**
   ```bash
   gh pr create --base main --head chore/release-vX.Y.Z --title "chore(release): vX.Y.Z - <Title>" --body "<Summary>"
   ```
5. **User PR Review & Approval Gate (Mandatory Pause):**
   Output the PR link and **STOP execution**. Wait for explicit user review and approval before merging.
6. **Merge PR:**
   ```bash
   gh pr merge <PR_NUMBER> --squash --delete-branch --admin
   ```
7. **Sync Local Main & Create Tag:**
   ```bash
   git checkout main && git pull origin main
   git tag -a vX.Y.Z -m "vX.Y.Z - <Description>"
   git push origin vX.Y.Z
   ```
8. **Publish GitHub Release:**
   ```bash
   gh release create vX.Y.Z --title "vX.Y.Z - <Title>" --notes "<Release Notes>"
   ```
   *(Attach signed, notarized `.dmg` artifacts and checksums once `v1.0.0` macOS packaging is active.)*
   *(Once `v1.0.0+` signed `.dmg` releases are live, run `make cask-mac` to render `target/packaging/Casks/quark.rb` from `SHA256SUMS.txt` and open a bump PR in `equationlabs/homebrew-tap`.)*
