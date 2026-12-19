//! Mounting a remote folder with `sshfs`, so a local CLI (the AI agent) can work
//! in it as if it were local. Needs the `sshfs` package and FUSE; both are
//! optional for everything else in this crate. No credentials are handled: the
//! mount reuses the user's ssh setup (agent, config, multiplexed connection).
use crate::Target;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

/// Whether `sshfs` and a way to unmount it are installed. Linux needs `sshfs` and
/// `fusermount3`; macOS needs `sshfs` (with macFUSE). Not available on Windows.
pub fn sshfs_available() -> bool {
    if cfg!(target_os = "linux") {
        on_path("sshfs") && (on_path("fusermount3") || on_path("fusermount"))
    } else if cfg!(target_os = "macos") {
        on_path("sshfs") && on_path("umount")
    } else {
        false
    }
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
        .unwrap_or(false)
}

/// A stable mount folder for one host and remote folder (so CLI sessions keyed
/// by working directory survive restarts).
pub fn mount_point(data_dir: &Path, label: &str, remote_root: &str) -> PathBuf {
    let slug: String = label
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    // FNV-1a: stable across runs, unlike `DefaultHasher`.
    let mut h: u64 = 0xcbf29ce484222325;
    for b in label.bytes().chain([0]).chain(remote_root.bytes()) {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    data_dir
        .join("remote-mounts")
        .join(format!("{slug}-{:08x}", h as u32))
}

/// Whether something is mounted at `path`: Linux reads `/proc/self/mountinfo`, macOS parses
/// the output of `mount`.
pub fn is_mounted(path: &Path) -> bool {
    if cfg!(target_os = "linux") {
        std::fs::read_to_string("/proc/self/mountinfo")
            .map(|t| mounted_in(&t, path))
            .unwrap_or(false)
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("mount")
            .output()
            .map(|o| mounted_in_bsd(&String::from_utf8_lossy(&o.stdout), path))
            .unwrap_or(false)
    } else {
        false
    }
}

/// `mount` output on macOS: `user@host:/dir on /mount/point (macfuse, nodev, ...)`.
fn mounted_in_bsd(output: &str, path: &Path) -> bool {
    output.lines().any(|l| {
        l.split_once(" on ")
            .and_then(|(_, rest)| rest.rsplit_once(" ("))
            .is_some_and(|(mp, _)| Path::new(mp) == path)
    })
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn mounted_in(mountinfo: &str, path: &Path) -> bool {
    mountinfo.lines().any(|l| {
        l.split(' ')
            .nth(4)
            .is_some_and(|mp| Path::new(&unescape(mp)) == path)
    })
}

/// mountinfo escapes space, tab, newline and backslash as octal.
fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(u8::is_ascii_digit) {
            let v = (b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0');
            out.push(v);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Arguments for `sshfs` (mount `remote_root` of `target` at `mount_point`).
pub(crate) fn sshfs_args(
    target: &Target,
    control_dir: &Path,
    extra: &[String],
    remote_root: &str,
    mount_point: &Path,
) -> Vec<String> {
    let mut a = vec![
        format!("{}:{remote_root}", target.destination),
        mount_point.display().to_string(),
        "-o".into(),
        format!(
            "reconnect,ServerAliveInterval=15,ServerAliveCountMax=3,BatchMode=yes,\
             ConnectTimeout={},cache_timeout={},ControlMaster=auto,ControlPath={}/%C,\
             ControlPersist={}h",
            crate::connect_timeout_secs(),
            crate::sshfs_cache_seconds(),
            control_dir.display(),
            crate::persist_hours()
        ),
    ];
    if let Some(p) = target.port {
        a.push("-p".into());
        a.push(p.to_string());
    }
    a.extend(extra.iter().cloned());
    a
}

/// Mounts the remote folder. Replaces a stale mount at the same place.
pub async fn mount(
    target: &Target,
    control_dir: &Path,
    extra: &[String],
    remote_root: &str,
    mount_point: &Path,
) -> Result<(), String> {
    if !sshfs_available() {
        return Err("sshfs is not installed".into());
    }
    if !remote_root.starts_with('/') {
        return Err("the remote folder must be an absolute path".into());
    }
    if is_mounted(mount_point) {
        unmount(mount_point);
    }
    std::fs::create_dir_all(mount_point)
        .map_err(|e| format!("cannot create the mount folder: {e}"))?;
    let out = tokio::time::timeout(
        Duration::from_secs(40),
        Command::new("sshfs")
            .args(sshfs_args(
                target,
                control_dir,
                extra,
                remote_root,
                mount_point,
            ))
            .kill_on_drop(true)
            .output(),
    )
    .await
    .map_err(|_| "timed out".to_string())?
    .map_err(|e| format!("could not run sshfs: {e}"))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(match crate::classify(&err) {
            crate::Check::NeedsTerminal(m) => format!("not connected ({m})"),
            _ => err
                .trim()
                .lines()
                .last()
                .unwrap_or("sshfs failed")
                .to_string(),
        });
    }
    if !is_mounted(mount_point) {
        return Err("sshfs finished but nothing is mounted".into());
    }
    Ok(())
}

/// Unmounts (blocking, quick). Falls back to a lazy/forced unmount if the folder is busy.
#[cfg(not(target_os = "linux"))]
pub fn unmount(mount_point: &Path) {
    if !cfg!(target_os = "macos") {
        return;
    }
    // A normal unmount first; forced only if the folder is busy.
    for args in [&[][..], &["-f"][..]] {
        let ok = std::process::Command::new("umount")
            .args(args)
            .arg(mount_point)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if ok || !is_mounted(mount_point) {
            return;
        }
    }
}

/// Unmounts (blocking, quick). Falls back to a lazy unmount if the folder is busy.
#[cfg(target_os = "linux")]
pub fn unmount(mount_point: &Path) {
    for tool in ["fusermount3", "fusermount"] {
        for flags in [&["-u"][..], &["-uz"][..]] {
            let ok = std::process::Command::new(tool)
                .args(flags)
                .arg(mount_point)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if ok || !is_mounted(mount_point) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mount_point_is_stable_and_distinct() {
        let d = Path::new("/data");
        let a = mount_point(d, "me@host:22", "/srv/app");
        assert_eq!(a, mount_point(d, "me@host:22", "/srv/app"));
        assert_ne!(a, mount_point(d, "me@host:22", "/srv/other"));
        assert_ne!(a, mount_point(d, "me@host2:22", "/srv/app"));
        // Windows joins with backslashes.
        assert!(a
            .to_string_lossy()
            .replace('\\', "/")
            .starts_with("/data/remote-mounts/me-host-22-"));
    }

    #[test]
    fn finds_mounts_in_bsd_mount_output() {
        let out = "/dev/disk3s1 on / (apfs, local)\nme@h:/srv on /Users/u/Library/x (macfuse, nodev, nosuid)\n";
        assert!(mounted_in_bsd(out, Path::new("/Users/u/Library/x")));
        assert!(!mounted_in_bsd(out, Path::new("/Users/u")));
    }

    #[test]
    fn finds_mounts_in_mountinfo() {
        let info = "36 25 0:32 / /home/u/.local/share/app/remote-mounts/x\\040y rw,nosuid - fuse.sshfs u@h:/r rw\n\
                    37 25 0:33 / /mnt/other rw - ext4 /dev/sda1 rw\n";
        assert!(mounted_in(info, Path::new("/mnt/other")));
        assert!(mounted_in(
            info,
            Path::new("/home/u/.local/share/app/remote-mounts/x y")
        ));
        assert!(!mounted_in(info, Path::new("/mnt")));
    }

    #[test]
    fn sshfs_args_carry_port_multiplexing_and_extras() {
        let t = Target::parse("me@h:2222").unwrap();
        let a = sshfs_args(
            &t,
            Path::new("/cd"),
            &["-o".into(), "IdentityFile=/k".into()],
            "/srv/app",
            Path::new("/mnt/x"),
        );
        assert_eq!(a[0], "me@h:/srv/app");
        assert_eq!(a[1], "/mnt/x");
        let opts = a[3].replace('\\', "/");
        assert!(opts.contains("BatchMode=yes") && opts.contains("ControlPath=/cd/%C"));
        let p = a.iter().position(|x| x == "-p").unwrap();
        assert_eq!(a[p + 1], "2222");
        assert!(a.ends_with(&["-o".to_string(), "IdentityFile=/k".to_string()]));
    }
}
