//! An optional, user-controlled check for a newer *release*.
//!
//! Design (deliberately conservative):
//! - It only ever looks at tagged GitHub releases, never at commits on a branch.
//! - It is off by default; the user can check manually or switch on a check at startup.
//! - It makes one anonymous request (no identifiers, no telemetry) using the system `curl`,
//!   so the app needs no HTTP/TLS stack of its own.
//! - The startup check never downloads or installs anything: it reports the version and a link.
//!   Only the user pressing "Check for updates" (or "Update now") installs, never anything automatic.
//!
//! Installing an update is only done when everything verifies:
//! the release's `SHA256SUMS` must carry a valid signature (`ssh-keygen -Y verify`) from the release
//! key whose public half is built into the app, and the downloaded file must match its hash. Only
//! tagged GitHub releases of the configured repository are ever considered. See `docs/RELEASING.md`.
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

/// The version this build was compiled as.
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// A file attached to a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    /// Always on github.com under the repository's `releases/download/` path.
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// The release page (always on github.com under the configured repository).
    pub url: String,
    pub assets: Vec<Asset>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateStatus {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    /// Downloading and verifying an update the user asked for.
    Installing,
    /// A new AppImage is in place: restart to use it.
    ReadyToRestart(PathBuf),
    /// A verified installer was downloaded: run it (the app closes first).
    InstallerReady(PathBuf),
    Failed(String),
}

/// Which kind of installation this is, and so how an update can be applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Platform {
    /// Running from an AppImage at this path: the file can be replaced in place.
    AppImage(PathBuf),
    /// Windows: download the installer and run it.
    WindowsInstaller,
    /// Anything else (a package, `cargo run`, macOS): open the release page.
    Manual(&'static str),
}

pub fn platform() -> Platform {
    if cfg!(windows) {
        return Platform::WindowsInstaller;
    }
    if cfg!(target_os = "linux") {
        if let Some(p) = std::env::var_os("APPIMAGE").map(PathBuf::from) {
            if p.is_file() {
                return Platform::AppImage(p);
            }
        }
        return Platform::Manual("In-app updating works for the AppImage. This copy was started another way: update it the way you installed it.");
    }
    Platform::Manual("In-app updating is not available on this system yet.")
}

/// The release asset that matches this installation.
pub fn asset_name(version: &str, platform: &Platform) -> Option<String> {
    match platform {
        Platform::AppImage(_) => Some(format!("claude-ide-{version}-x86_64.AppImage")),
        Platform::WindowsInstaller => Some(format!("claude-ide-{version}-windows-x64-setup.exe")),
        Platform::Manual(_) => None,
    }
}

/// The public release-signing key built into the app (`ssh-ed25519 AAAA…`), or `None` while it
/// is still the placeholder (then no update can be verified, so none is installed).
pub fn signing_key() -> Option<String> {
    parse_pubkey(include_str!("../../../packaging/release-signing.pub"))
}

/// Accepts exactly one `ssh-ed25519 <base64> [comment]` line.
pub fn parse_pubkey(text: &str) -> Option<String> {
    let line = text.trim();
    let mut parts = line.split_whitespace();
    let (kind, key) = (parts.next()?, parts.next()?);
    let ok = kind == "ssh-ed25519"
        && !line.contains('\n')
        && key.len() >= 60
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    ok.then(|| format!("{kind} {key}"))
}

/// The identity and namespace release signatures are made and checked with.
pub const SIGNER: &str = "claude-ide-release";

/// `1.2.3`, `v1.2.3` or `1.2.3+build` as numbers. Pre-releases (`1.2.3-rc1`) are not versions
/// we offer, so they return `None`.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches('v');
    let core = s.split('+').next()?;
    if core.contains('-') {
        return None;
    }
    let mut it = core.split('.');
    let (a, b, c) = (it.next()?, it.next()?, it.next()?);
    if it.next().is_some() {
        return None;
    }
    Some((a.parse().ok()?, b.parse().ok()?, c.parse().ok()?))
}

/// Whether `latest` is a strictly newer release than `current`.
pub fn is_newer(current: &str, latest: &str) -> bool {
    match (parse_version(current), parse_version(latest)) {
        (Some(c), Some(l)) => l > c,
        // The running build is a pre-release or unparsable: offer any real release.
        (None, Some(_)) => true,
        _ => false,
    }
}

/// Reads GitHub's "latest release" JSON. Only accepts a release page inside `repo`.
pub fn parse_latest(json: &str, repo: &str) -> Result<Release, String> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| format!("unexpected reply: {e}"))?;
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Err("the latest release is not a final release".into());
    }
    let tag = v["tag_name"].as_str().ok_or("the reply has no tag_name")?;
    let version = parse_version(tag).ok_or_else(|| format!("“{tag}” is not a version number"))?;
    let url = v["html_url"].as_str().ok_or("the reply has no html_url")?;
    // The link is opened in a browser: never trust it to point anywhere else.
    if !url.starts_with(&format!("https://github.com/{repo}/releases/"))
        || url.chars().any(char::is_whitespace)
    {
        return Err("the release link is not on the project's GitHub page".into());
    }
    let prefix = format!("https://github.com/{repo}/releases/download/");
    let assets = v["assets"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    let name = a["name"].as_str()?;
                    let url = a["browser_download_url"].as_str()?;
                    let safe = !name.is_empty()
                        && name.len() <= 120
                        && name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
                    // Only files hosted by this repository's release, under a plain file name.
                    (safe && url.starts_with(&prefix) && !url.chars().any(char::is_whitespace))
                        .then(|| Asset {
                            name: name.to_string(),
                            url: url.to_string(),
                        })
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Release {
        version: format!("{}.{}.{}", version.0, version.1, version.2),
        url: url.to_string(),
        assets,
    })
}

// ---- installing an update (blocking; run it on a worker thread) ----

/// Reads `sha256sum` output: `<64 hex>  <name>` (a `*` may precede the name).
pub fn parse_sums(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|l| {
            let (hash, name) = l.split_once(char::is_whitespace)?;
            let name = name.trim().trim_start_matches('*');
            (hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()) && !name.is_empty())
                .then(|| (name.to_string(), hash.to_lowercase()))
        })
        .collect()
}

pub fn sha256_hex(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Checks `sig` (made by `ssh-keygen -Y sign`) over the file `message` against the release key.
pub fn verify_signature(
    message: &Path,
    sig: &Path,
    pubkey: &str,
    work: &Path,
) -> Result<(), String> {
    let pubkey = parse_pubkey(pubkey).ok_or("the app has no valid update signing key")?;
    let signers = work.join("allowed_signers");
    std::fs::write(
        &signers,
        format!("{SIGNER} namespaces=\"{SIGNER}\" {pubkey}\n"),
    )
    .map_err(|e| e.to_string())?;
    let input = std::fs::File::open(message).map_err(|e| e.to_string())?;
    let mut keygen = std::process::Command::new("ssh-keygen");
    let out = agents::quiet_std(&mut keygen)
        .args(["-Y", "verify", "-f"])
        .arg(&signers)
        .args(["-I", SIGNER, "-n", SIGNER, "-s"])
        .arg(sig)
        .stdin(Stdio::from(input))
        .output()
        .map_err(|e| format!("could not run ssh-keygen to verify the signature ({e})"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err("the release's signature is not valid".into())
    }
}

/// Downloads an https URL to `dest` with the system `curl` (https only, size and time limits).
pub fn download(url: &str, dest: &Path) -> Result<(), String> {
    if !url.starts_with("https://") {
        return Err("refusing a non-https download".into());
    }
    let mut curl = std::process::Command::new("curl");
    let out = agents::quiet_std(&mut curl)
        .args([
            "-fsSL",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--max-time",
            "900",
            "--max-filesize",
            "400000000",
            "-o",
        ])
        .arg(dest)
        .arg(url)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("could not run curl ({e})"))?;
    if out.status.success() {
        Ok(())
    } else {
        let _ = std::fs::remove_file(dest);
        Err(String::from_utf8_lossy(&out.stderr)
            .trim()
            .lines()
            .last()
            .unwrap_or("download failed")
            .to_string())
    }
}

/// What installing an update left the user to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// The AppImage was replaced: start it again.
    Restart(PathBuf),
    /// A verified installer is ready to run.
    Installer(PathBuf),
}

/// Downloads and verifies an update, then puts it in place. Nothing is kept unless the
/// signature on `SHA256SUMS` and the file's hash both check out.
pub fn apply_update(
    release: &Release,
    platform: &Platform,
    work: &Path,
    pubkey: &str,
) -> Result<Applied, String> {
    apply_update_with(release, platform, work, pubkey, &download)
}

/// `apply_update` with the download step supplied (tests serve local files).
pub fn apply_update_with(
    release: &Release,
    platform: &Platform,
    work: &Path,
    pubkey: &str,
    download: &dyn Fn(&str, &Path) -> Result<(), String>,
) -> Result<Applied, String> {
    let name = asset_name(&release.version, platform)
        .ok_or("this installation cannot be updated in place")?;
    let find = |n: &str| release.assets.iter().find(|a| a.name == n);
    let asset = find(&name).ok_or_else(|| format!("the release has no {name}"))?;
    let (sums, sig) = (
        find("SHA256SUMS").ok_or("this release has no SHA256SUMS")?,
        find("SHA256SUMS.sig")
            .ok_or("this release is not signed, so it cannot be installed from here")?,
    );
    std::fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let (sums_path, sig_path) = (work.join("SHA256SUMS"), work.join("SHA256SUMS.sig"));
    download(&sums.url, &sums_path)?;
    download(&sig.url, &sig_path)?;
    verify_signature(&sums_path, &sig_path, pubkey, work)?;
    let table = parse_sums(&std::fs::read_to_string(&sums_path).map_err(|e| e.to_string())?);
    let expected = table
        .get(&name)
        .ok_or_else(|| format!("{name} is not in the signed checksums"))?;
    let dest = match platform {
        // Next to the running file, so the final rename stays on one filesystem (atomic).
        Platform::AppImage(current) => PathBuf::from(format!("{}.new", current.display())),
        _ => work.join(&name),
    };
    download(&asset.url, &dest)?;
    let actual = sha256_hex(&dest).map_err(|e| e.to_string())?;
    if &actual != expected {
        let _ = std::fs::remove_file(&dest);
        return Err("the download does not match the signed checksum, so it was discarded".into());
    }
    match platform {
        Platform::AppImage(current) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o755))
                    .map_err(|e| e.to_string())?;
            }
            std::fs::rename(&dest, current)
                .map_err(|e| format!("could not replace the AppImage ({e})"))?;
            Ok(Applied::Restart(current.clone()))
        }
        _ => Ok(Applied::Installer(dest)),
    }
}

/// Asks GitHub for the latest release of `repo` (one anonymous request via `curl`).
pub async fn fetch_latest(repo: &str) -> Result<Release, String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let mut curl = Command::new("curl");
    let out = tokio::time::timeout(
        Duration::from_secs(15),
        agents::quiet(&mut curl)
            .args([
                "-fsSL",
                "--max-time",
                "10",
                "-H",
                "Accept: application/vnd.github+json",
            ])
            .arg("-H")
            .arg(format!("User-Agent: claude-ide/{CURRENT}"))
            .arg(&url)
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| "timed out".to_string())?
    .map_err(|e| format!("could not run curl ({e}); install curl or download releases by hand"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        // curl -f turns an HTTP 404 into exit code 22: the repository has no release yet.
        return Err(if out.status.code() == Some(22) {
            "no release has been published yet".into()
        } else {
            err.trim()
                .lines()
                .last()
                .unwrap_or("request failed")
                .to_string()
        });
    }
    parse_latest(&String::from_utf8_lossy(&out.stdout), repo)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn parses_and_compares_versions() {
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("0.10.0+build5"), Some((0, 10, 0)));
        for bad in ["1.2", "1.2.3.4", "1.2.3-rc1", "latest", "", "v1.x.3"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
        assert!(
            is_newer("0.1.0", "v0.1.1")
                && is_newer("0.9.0", "0.10.0")
                && is_newer("1.0.0", "2.0.0")
        );
        assert!(!is_newer("0.1.0", "0.1.0") && !is_newer("1.0.0", "0.9.9"));
        assert!(
            !is_newer("0.1.0", "0.2.0-rc1"),
            "pre-releases are never offered"
        );
        assert!(
            is_newer("0.1.0-dev", "0.1.0"),
            "a pre-release build is older than the release"
        );
    }

    #[core::prelude::v1::test]
    fn reads_the_latest_release_reply_and_rejects_odd_links() {
        let ok = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/o/r/releases/tag/v0.2.0","draft":false,"prerelease":false}"#;
        assert_eq!(
            parse_latest(ok, "o/r").unwrap(),
            Release {
                version: "0.2.0".into(),
                url: "https://github.com/o/r/releases/tag/v0.2.0".into(),
                assets: vec![]
            }
        );
        let other_repo = ok.replace("o/r", "evil/x");
        assert!(parse_latest(&other_repo, "o/r").is_err());
        let phishing =
            r#"{"tag_name":"v0.2.0","html_url":"https://github.com.evil.example/o/r/releases/x"}"#;
        assert!(parse_latest(phishing, "o/r").is_err());
        let pre = ok.replace("\"prerelease\":false", "\"prerelease\":true");
        assert!(parse_latest(&pre, "o/r").is_err());
        assert!(parse_latest("not json", "o/r").is_err());
        assert!(parse_latest(
            r#"{"tag_name":"nightly","html_url":"https://github.com/o/r/releases/x"}"#,
            "o/r"
        )
        .is_err());
    }

    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("upd-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn has_ssh_keygen() -> bool {
        std::process::Command::new("ssh-keygen")
            .arg("-?")
            .output()
            .is_ok()
    }

    /// Makes a throwaway key; returns (private key path, public key line).
    fn make_key(dir: &Path, name: &str) -> (PathBuf, String) {
        let key = dir.join(name);
        let ok = std::process::Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-C", "test", "-f"])
            .arg(&key)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        let public = std::fs::read_to_string(format!("{}.pub", key.display())).unwrap();
        (key, parse_pubkey(&public).expect("a valid public key"))
    }

    fn sign(key: &Path, file: &Path, namespace: &str) {
        let ok = std::process::Command::new("ssh-keygen")
            .args(["-Y", "sign", "-n", namespace, "-f"])
            .arg(key)
            .arg(file)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok);
    }

    #[core::prelude::v1::test]
    fn release_assets_are_restricted_to_the_repository() {
        let json = r#"{"tag_name":"v0.2.0","html_url":"https://github.com/o/r/releases/tag/v0.2.0","assets":[
          {"name":"claude-ide-0.2.0-x86_64.AppImage","browser_download_url":"https://github.com/o/r/releases/download/v0.2.0/claude-ide-0.2.0-x86_64.AppImage"},
          {"name":"SHA256SUMS","browser_download_url":"https://github.com/o/r/releases/download/v0.2.0/SHA256SUMS"},
          {"name":"../evil","browser_download_url":"https://github.com/o/r/releases/download/v0.2.0/evil"},
          {"name":"other","browser_download_url":"https://evil.example/o/r/releases/download/x"},
          {"name":"also-other","browser_download_url":"https://github.com/someone/else/releases/download/x/y"}]}"#;
        let r = parse_latest(json, "o/r").unwrap();
        let names: Vec<_> = r.assets.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["claude-ide-0.2.0-x86_64.AppImage", "SHA256SUMS"]);
    }

    #[core::prelude::v1::test]
    fn picks_the_right_asset_and_reads_checksums() {
        assert_eq!(
            asset_name("0.2.0", &Platform::AppImage("/x".into())).unwrap(),
            "claude-ide-0.2.0-x86_64.AppImage"
        );
        assert_eq!(
            asset_name("0.2.0", &Platform::WindowsInstaller).unwrap(),
            "claude-ide-0.2.0-windows-x64-setup.exe"
        );
        assert!(asset_name("0.2.0", &Platform::Manual("x")).is_none());
        let h = "a".repeat(64);
        let sums = parse_sums(&format!(
            "{h}  file-one\n{h} *file-two\nnot a checksum line\n{}  short\n",
            "b".repeat(10)
        ));
        assert_eq!(sums.len(), 2);
        assert_eq!(sums["file-two"], h);
        assert!(
            parse_pubkey("UNSET: run ssh-keygen").is_none(),
            "the placeholder is not a key"
        );
        assert!(parse_pubkey("ssh-rsa AAAAB3NzaC1yc2E").is_none());
    }

    #[core::prelude::v1::test]
    fn signatures_verify_only_for_the_right_key_message_and_namespace() {
        if !has_ssh_keygen() {
            return;
        }
        let d = tmpdir("sig");
        let (key, public) = make_key(&d, "release");
        let (other_key, other_public) = make_key(&d, "other");
        let sums = d.join("SHA256SUMS");
        std::fs::write(&sums, "abc  file\n").unwrap();
        sign(&key, &sums, SIGNER);
        let sig = d.join("SHA256SUMS.sig");
        assert!(sig.is_file());
        assert!(verify_signature(&sums, &sig, &public, &d).is_ok());
        // A different key must not be accepted.
        assert!(verify_signature(&sums, &sig, &other_public, &d).is_err());
        // A changed message must not be accepted.
        std::fs::write(&sums, "abc  tampered\n").unwrap();
        assert!(verify_signature(&sums, &sig, &public, &d).is_err());
        // A signature made for another purpose (namespace) must not be accepted.
        std::fs::write(&sums, "abc  file\n").unwrap();
        std::fs::remove_file(&sig).unwrap(); // ssh-keygen would keep the old signature file
        sign(&key, &sums, "something-else");
        assert!(verify_signature(&sums, &sig, &public, &d).is_err());
        let _ = other_key;
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Serves "downloads" from local files so the whole install path runs for real.
    fn local_release(
        dir: &Path,
        version: &str,
        payload: &[u8],
        key: &Path,
        tamper: bool,
    ) -> Release {
        let name = format!("claude-ide-{version}-x86_64.AppImage");
        let asset = dir.join(&name);
        std::fs::write(&asset, payload).unwrap();
        let sums = dir.join("SHA256SUMS");
        std::fs::write(&sums, format!("{}  {name}\n", sha256_hex(&asset).unwrap())).unwrap();
        sign(key, &sums, SIGNER);
        if tamper {
            std::fs::write(&asset, b"malicious replacement").unwrap();
        }
        let url = |n: &str| format!("file://{}", dir.join(n).display());
        Release {
            version: version.into(),
            url: String::new(),
            assets: ["SHA256SUMS", "SHA256SUMS.sig", name.as_str()]
                .iter()
                .map(|n| Asset {
                    name: (*n).into(),
                    url: url(n),
                })
                .collect(),
        }
    }

    /// A "download" that copies from the local folder named by a `file://` URL.
    fn local_fetch(url: &str, dest: &Path) -> Result<(), String> {
        std::fs::copy(url.trim_start_matches("file://"), dest)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    #[core::prelude::v1::test]
    fn installing_an_update_replaces_the_appimage_only_when_everything_verifies() {
        if !has_ssh_keygen() {
            return;
        }
        let d = tmpdir("apply");
        let (key, public) = make_key(&d, "release");
        let (_, other_public) = make_key(&d, "attacker");
        let current = d.join("claude-ide.AppImage");
        let platform = Platform::AppImage(current.clone());
        let fresh = |name: &str, payload: &[u8], tamper: bool| {
            let site = d.join(name);
            std::fs::create_dir_all(&site).unwrap();
            local_release(&site, "0.2.0", payload, &key, tamper)
        };
        let work = d.join("work");

        // A good release: verified, then the installed file is replaced atomically and is executable.
        std::fs::write(&current, b"old version").unwrap();
        let good = fresh("good", b"new version", false);
        let done = apply_update_with(&good, &platform, &work, &public, &local_fetch).unwrap();
        assert_eq!(done, Applied::Restart(current.clone()));
        assert_eq!(std::fs::read(&current).unwrap(), b"new version");
        assert!(
            !d.join("claude-ide.AppImage.new").exists(),
            "no leftover temp file"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&current).unwrap().permissions().mode() & 0o111,
                0o111
            );
        }

        // Every failure leaves the installed file exactly as it was.
        let refuse = |release: &Release, key: &str, why: &str| {
            std::fs::write(&current, b"old version").unwrap();
            let err = apply_update_with(release, &platform, &work, key, &local_fetch).unwrap_err();
            assert!(err.contains(why), "{err}");
            assert_eq!(std::fs::read(&current).unwrap(), b"old version", "{why}");
            assert!(
                !d.join("claude-ide.AppImage.new").exists(),
                "{why}: temp file removed"
            );
        };
        refuse(
            &fresh("tampered", b"new version", true),
            &public,
            "does not match the signed checksum",
        );
        refuse(&good, &other_public, "signature is not valid");
        refuse(&good, "UNSET", "no valid update signing key");
        let mut unsigned = fresh("unsigned", b"new version", false);
        unsigned.assets.retain(|a| a.name != "SHA256SUMS.sig");
        refuse(&unsigned, &public, "not signed");
        let mut no_asset = fresh("noasset", b"new version", false);
        no_asset.assets.retain(|a| !a.name.ends_with(".AppImage"));
        refuse(
            &no_asset,
            &public,
            "has no claude-ide-0.2.0-x86_64.AppImage",
        );
        // And the real downloader never fetches anything but https.
        assert!(download("http://example.com/x", &work.join("x")).is_err());
        assert!(download("file:///etc/passwd", &work.join("y")).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
