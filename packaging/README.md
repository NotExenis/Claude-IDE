# Packaging assets

- `icons/icon.svg` is the logo (source of truth; a copy lives in `crates/ui/assets/`);
  `icon-*.png` are exports and `icon.ico` is the multi-size Windows icon.
  Regenerate: `rsvg-convert -w SIZE -h SIZE icon.svg -o icon-SIZE.png`, then
  `magick icon-16.png icon-32.png icon-48.png icon-64.png icon-128.png icon-256.png icon.ico`.
- `linux/claude-ide.desktop` is the desktop entry. Install it with the binary:
  `install -Dm755 target/release/ui ~/.local/bin/claude-ide`,
  `install -Dm644 packaging/linux/claude-ide.desktop ~/.local/share/applications/`,
  `install -Dm644 packaging/icons/icon-256.png ~/.local/share/icons/hicolor/256x256/apps/claude-ide.png`.
- Windows: embed `icons/icon.ico` in the executable when building the installer
  (not wired into the build yet). macOS needs an `.icns` made from the PNGs.

## Release packages (built by `.github/workflows/release.yml`)

Tag `vX.Y.Z` (it must equal `version` in `Cargo.toml`) and push the tag. CI builds, then creates a
**draft** release for you to review and publish.

- **AppImage** (`appimage/build-appimage.sh`): built on Ubuntu 22.04 so the glibc requirement stays
  low; GPU/Vulkan/Wayland libraries are not bundled (they must match the host). It embeds update
  information for AppImageUpdate (user-started delta updates from GitHub releases).
  *One-time step:* CI downloads `appimagetool` 1.9.0 and checks it against
  `appimage/appimagetool.sha256`. Fill that file in once, from a download you trust:
  `curl -fsSLO https://github.com/AppImage/appimagetool/releases/download/1.9.0/appimagetool-x86_64.AppImage`
  then `sha256sum appimagetool-x86_64.AppImage` and paste the hash. CI refuses to run while it is a placeholder.
- **Windows** (`windows/installer.iss`, Inno Setup): a per-user installer and a portable zip. The exe
  embeds the icon, a DPI-aware manifest and version info (`crates/ui/build.rs`). Unsigned for now;
  signing options for open source projects (for example SignPath Foundation) are listed in
  `docs/ROADMAP.md`.
- **Checksums and provenance**: `SHA256SUMS` is attached, and every asset gets a GitHub build-provenance
  attestation.
