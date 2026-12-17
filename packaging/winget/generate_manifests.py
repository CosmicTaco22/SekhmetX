#!/usr/bin/env python3
"""Generate Winget v1.10.0 multi-file manifests for a SekhmetX GitHub Release.

Usage:
    python3 packaging/winget/generate_manifests.py \
        --version 0.9.44 \
        --sha256sums artifacts/SHA256SUMS \
        --out dist/winget
"""

from __future__ import annotations

import argparse
from pathlib import Path

PACKAGE_ID = "CosmicTaco22.SekhmetX"
REPO_SLUG = "CosmicTaco22/SekhmetX"
PRODUCT_CODE = "{8F3C2B1E-5D7A-4C9E-9B21-6A0E4F7D2C13}_is1"
MANIFEST_VERSION = "1.10.0"


def parse_sha256sums(path: Path) -> dict[str, str]:
    sums: dict[str, str] = {}
    for raw in path.read_text(encoding="utf-8").splitlines():
        parts = raw.strip().split()
        if len(parts) < 2:
            continue
        digest = parts[0].strip().upper()
        name = parts[1].lstrip("*").rsplit("/", 1)[-1].rsplit("\\", 1)[-1]
        if len(digest) == 64:
            sums[name] = digest
    return sums


def generate(version: str, sums: dict[str, str], out_dir: Path, release_notes: str = "") -> list[Path]:
    ver = version.lstrip("vV")
    tag = f"v{ver}"
    manifest_dir = out_dir / "manifests" / "c" / "CosmicTaco22" / "SekhmetX" / ver
    manifest_dir.mkdir(parents=True, exist_ok=True)

    installers: list[tuple[str, str, str]] = []
    for arch, slug in [("x64", "windows-x86_64"), ("arm64", "windows-arm64")]:
        asset = f"sekhmetx-{tag}-{slug}-setup.exe"
        if asset in sums:
            url = f"https://github.com/{REPO_SLUG}/releases/download/{tag}/{asset}"
            installers.append((arch, url, sums[asset]))

    if not installers:
        raise SystemExit(
            f"No Windows Inno Setup installers (*-setup.exe) found in SHA256SUMS for {tag}."
        )

    version_yaml = f"""# yaml-language-server: $schema=https://aka.ms/winget-manifest.version.{MANIFEST_VERSION}.schema.json
PackageIdentifier: {PACKAGE_ID}
PackageVersion: {ver}
DefaultLocale: en-US
ManifestType: version
ManifestVersion: {MANIFEST_VERSION}
"""

    installer_blocks = []
    for arch, url, sha in installers:
        installer_blocks.append(
            f"""- Architecture: {arch}
  InstallerUrl: {url}
  InstallerSha256: {sha}"""
        )
    installers_text = "\n".join(installer_blocks)

    installer_yaml = f"""# yaml-language-server: $schema=https://aka.ms/winget-manifest.installer.{MANIFEST_VERSION}.schema.json
PackageIdentifier: {PACKAGE_ID}
PackageVersion: {ver}
InstallerLocale: en-US
InstallerType: inno
Scope: user
InstallModes:
- interactive
- silent
- silentWithProgress
UpgradeBehavior: install
Commands:
- sekhmetx
ProductCode: '{PRODUCT_CODE}'
AppsAndFeaturesEntries:
- DisplayName: SekhmetX
  Publisher: SekhmetX contributors
  ProductCode: '{PRODUCT_CODE}'
  InstallerType: inno
Installers:
{installers_text}
ManifestType: installer
ManifestVersion: {MANIFEST_VERSION}
"""

    notes_section = ""
    cleaned_notes = release_notes.strip()
    if cleaned_notes:
        indented = "\n".join(
            f"  {line}" if line.strip() else "" for line in cleaned_notes.splitlines()[:60]
        )
        notes_section = f"ReleaseNotes: |-\n{indented}\n"

    locale_yaml = f"""# yaml-language-server: $schema=https://aka.ms/winget-manifest.defaultLocale.{MANIFEST_VERSION}.schema.json
PackageIdentifier: {PACKAGE_ID}
PackageVersion: {ver}
PackageLocale: en-US
Publisher: SekhmetX contributors
PublisherUrl: https://github.com/{REPO_SLUG}
PublisherSupportUrl: https://github.com/{REPO_SLUG}/issues
PackageName: SekhmetX
PackageUrl: https://github.com/{REPO_SLUG}
License: LGPL-3.0-or-later
LicenseUrl: https://github.com/{REPO_SLUG}/blob/master/LICENSE
ShortDescription: Fast, native DICOM viewer for radiology (rebuilt in Rust from IsiX)
Description: >-
  SekhmetX is a fast, native cross-platform DICOM viewer with 2D reading, linked
  three-plane and oblique MPR, curved MPR, GPU 3D volume rendering, calibrated
  measurements, PACS/DICOMweb networking, and study anonymization. Not certified
  for primary diagnosis.
Moniker: sekhmetx
Tags:
- dicom
- medical-imaging
- mpr
- pacs
- radiology
- viewer
{notes_section}ReleaseNotesUrl: https://github.com/{REPO_SLUG}/releases/tag/{tag}
ManifestType: defaultLocale
ManifestVersion: {MANIFEST_VERSION}
"""

    files = [
        (manifest_dir / f"{PACKAGE_ID}.yaml", version_yaml),
        (manifest_dir / f"{PACKAGE_ID}.installer.yaml", installer_yaml),
        (manifest_dir / f"{PACKAGE_ID}.locale.en-US.yaml", locale_yaml),
    ]
    written: list[Path] = []
    for path, content in files:
        path.write_text(content, encoding="utf-8", newline="\n")
        written.append(path)
    return written


def main() -> None:
    parser = argparse.ArgumentParser(description="Generate Winget manifests for SekhmetX")
    parser.add_argument("--version", required=True, help="Release version (e.g. 0.9.44 or v0.9.44)")
    parser.add_argument("--sha256sums", required=True, type=Path, help="Path to SHA256SUMS")
    parser.add_argument("--out", required=True, type=Path, help="Output directory")
    parser.add_argument("--notes", type=Path, default=None, help="Optional RELEASE_NOTES.md path")
    args = parser.parse_args()

    sums = parse_sha256sums(args.sha256sums)
    notes = args.notes.read_text(encoding="utf-8") if args.notes and args.notes.exists() else ""
    written = generate(args.version, sums, args.out, notes)
    for p in written:
        print(f"Wrote {p}")


if __name__ == "__main__":
    main()
