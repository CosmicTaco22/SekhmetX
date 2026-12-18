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
brew install --cask sekhmetx
```

If `SekhmetX.app` is already in `/Applications` from a manual download and you want Homebrew to take over and overwrite it:

```bash
brew install --cask --force sekhmetx
```

To update later:

```bash
brew upgrade --cask sekhmetx
```

The Cask's `postflight` step automatically runs `xattr -cr /Applications/SekhmetX.app` and `codesign --force --deep --sign - /Applications/SekhmetX.app` on both initial install and every `brew upgrade` so it opens cleanly on macOS.

---

## 2. Winget (Windows x64 & ARM64)

1. For the **very first** submission to `microsoft/winget-pkgs`, download the
   `package-winget` artifact from a release run (it contains the three YAML files
   under `manifests/c/CosmicTaco22/SekhmetX/<version>/`) and open a Pull Request
   to [`microsoft/winget-pkgs`](https://github.com/microsoft/winget-pkgs).
2. To automate every future release, create a GitHub Personal Access Token with
   `public_repo` permission and save it as the repository secret **`WINGET_TOKEN`**.
   The workflow will automatically open a version-bump PR to `microsoft/winget-pkgs`
   on every tag.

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
