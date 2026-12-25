# Package Manager Distribution (Homebrew, Winget & Chocolatey)

Every tagged release (`vX.Y.Z`) automatically builds and uploads ready-to-publish
package files for **Homebrew**, **Winget**, and **Chocolatey** inside the
[Release workflow](../.github/workflows/release.yml).

Automatic publishing to each store activates as soon as its one-time GitHub
repository secret is added (under **GitHub → Settings → Secrets and variables → Actions**).
If a secret is not configured yet, the release still succeeds and uploads the
generated package files as workflow artifacts.

---

## 1. Homebrew (macOS — Apple Silicon)

1. Create an empty public GitHub repository named **`CosmicTaco22/homebrew-sekhmetx`**.
2. Create a GitHub fine-grained Personal Access Token with **Contents: Read and write**
   access to `CosmicTaco22/homebrew-sekhmetx`, and save it as the repository secret
   **`HOMEBREW_TAP_TOKEN`** in `CosmicTaco22/SekhmetX`.
3. On every release, the workflow automatically updates `Casks/sekhmetx.rb` with
   the new version and SHA-256.

Users install and update with:

```bash
brew tap CosmicTaco22/sekhmetx
brew trust --cask CosmicTaco22/sekhmetx/sekhmetx
brew install --cask --force sekhmetx
```

Using `--force` works for both fresh installs and replacing an existing manual copy in `/Applications/SekhmetX.app` without Homebrew complaining.

To update later:

```bash
brew upgrade --cask sekhmetx
```

The Cask's `postflight` step automatically runs `xattr -cr /Applications/SekhmetX.app` and `codesign --force --deep --sign - /Applications/SekhmetX.app` on both initial install and every `brew upgrade` so it opens cleanly on macOS.

---

## 2. Winget (Windows x64 & ARM64)

1. Create a classic GitHub Personal Access Token with **`public_repo`** permission
   and save it as the repository secret **`WINGET_TOKEN`** in
   `CosmicTaco22/SekhmetX`.
2. On the **very first** release after `WINGET_TOKEN` is added, the workflow
   automatically forks `microsoft/winget-pkgs`, commits the generated Winget
   v1.10.0 manifests (`manifests/c/CosmicTaco22/SekhmetX/<version>/`), and opens
   the initial Pull Request to [`microsoft/winget-pkgs`](https://github.com/microsoft/winget-pkgs).
3. On every subsequent release, the workflow automatically opens a version-bump
   PR to `microsoft/winget-pkgs`.

Once merged into `microsoft/winget-pkgs`, users install and update with:

```powershell
winget install CosmicTaco22.SekhmetX
winget upgrade CosmicTaco22.SekhmetX
```

---

## 3. Chocolatey (Windows x64)

Every release automatically packs `sekhmetx.<version>.nupkg` and attaches it to
the GitHub Release (so you can also test it locally with
`choco install sekhmetx --source .`).

To publish automatically to the Chocolatey Community Repository:

1. Create a free account at <https://community.chocolatey.org/> and copy your
   API key from your account page.
2. Save it as the repository secret **`CHOCOLATEY_API_KEY`** in
   `CosmicTaco22/SekhmetX`.
3. On every release, the workflow pushes the `.nupkg` automatically.

Once approved by Chocolatey moderation, users install and update with:

```powershell
choco install sekhmetx
choco upgrade sekhmetx
```

---

## 4. Publishing Winget / Chocolatey for an Already-Tagged Release

If you add `WINGET_TOKEN` or `CHOCOLATEY_API_KEY` *after* a release was already
tagged, open **GitHub → Actions → Publish Package Managers (Winget & Chocolatey) → Run workflow**,
enter the existing tag (e.g. `v0.9.51`), and it will publish to Winget and Chocolatey
in ~1 minute without rebuilding any binaries.
