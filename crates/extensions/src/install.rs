//! Installed extensions: one folder per id under the extensions root, with a small state
//! file next to the files. Installing copies only the checked files and verifies the copy.
use crate::manifest::{valid_id, Manifest, Permission};
use crate::package::{self, Package, MANIFEST_FILE};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const STATE_FILE: &str = ".install.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct State {
    enabled: bool,
    granted: Vec<Permission>,
    hash: String,
    #[serde(default)]
    source: Option<String>,
}

/// Whether the files on disk still match what was checked at install time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Integrity {
    Ok,
    /// Files changed (or were added/removed) since install: the extension will not run.
    Modified(String),
}

#[derive(Debug, Clone)]
pub struct Installed {
    pub manifest: Manifest,
    pub dir: PathBuf,
    pub enabled: bool,
    /// What the user approved at install time.
    pub granted: Vec<Permission>,
    pub source: Option<String>,
    pub integrity: Integrity,
}

impl Installed {
    /// Whether it should run: enabled and untampered.
    pub fn runnable(&self) -> bool {
        self.enabled && self.integrity == Integrity::Ok
    }

    /// The `.wasm` bytes, read only if the files still verify.
    pub fn module_bytes(&self) -> Result<Option<Vec<u8>>, String> {
        let Some(w) = &self.manifest.wasm else {
            return Ok(None);
        };
        if let Integrity::Modified(why) = &self.integrity {
            return Err(why.clone());
        }
        std::fs::read(self.dir.join(&w.module))
            .map(Some)
            .map_err(|e| e.to_string())
    }

    /// A theme / snippet file's text, only if the files still verify.
    pub fn read_text(&self, rel: &str) -> Result<String, String> {
        if let Integrity::Modified(why) = &self.integrity {
            return Err(why.clone());
        }
        std::fs::read_to_string(self.dir.join(rel)).map_err(|e| format!("{rel}: {e}"))
    }
}

fn state_path(dir: &Path) -> PathBuf {
    dir.join(STATE_FILE)
}

fn write_state(dir: &Path, s: &State) -> std::io::Result<()> {
    let tmp = dir.join(".install.json.tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(s).map_err(std::io::Error::other)?,
    )?;
    std::fs::rename(tmp, state_path(dir))
}

/// Installs a checked package under `root`, replacing an older version of the same id.
/// `package.manifest.permissions()` is what the user approved. The copy is verified against
/// the package hash before it goes live.
pub fn install(package: &Package, root: &Path, source: Option<&str>) -> Result<Installed, String> {
    let id = &package.manifest.id;
    if !valid_id(id) {
        return Err("invalid extension id".into());
    }
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let staging = root.join(format!(".installing-{id}"));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let copy = || -> Result<(), String> {
        for f in &package.files {
            let to = staging.join(&f.rel);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            std::fs::copy(package.dir.join(&f.rel), &to).map_err(|e| format!("{}: {e}", f.rel))?;
        }
        let copied = package::hash_dir(&staging)?;
        if copied != package.hash {
            return Err("the files changed while they were being copied; try again".into());
        }
        write_state(
            &staging,
            &State {
                enabled: true,
                granted: package.manifest.permissions(),
                hash: package.hash.clone(),
                source: source.map(str::to_owned),
            },
        )
        .map_err(|e| e.to_string())
    };
    if let Err(e) = copy() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    let live = root.join(id);
    let old = root.join(format!(".old-{id}"));
    let _ = std::fs::remove_dir_all(&old);
    if live.exists() {
        std::fs::rename(&live, &old).map_err(|e| e.to_string())?;
    }
    if let Err(e) = std::fs::rename(&staging, &live) {
        let _ = std::fs::rename(&old, &live); // put the previous version back
        return Err(e.to_string());
    }
    let _ = std::fs::remove_dir_all(&old);
    load_one(&live).ok_or_else(|| "the installed extension could not be read back".to_string())
}

fn load_one(dir: &Path) -> Option<Installed> {
    let state: State = serde_json::from_slice(&std::fs::read(state_path(dir)).ok()?).ok()?;
    let manifest = Manifest::parse(&std::fs::read_to_string(dir.join(MANIFEST_FILE)).ok()?).ok()?;
    // The folder name is the id: anything else is not something we installed.
    if dir.file_name()?.to_str()? != manifest.id {
        return None;
    }
    let integrity = match package::hash_dir(dir) {
        Ok(h) if h == state.hash => Integrity::Ok,
        Ok(_) => Integrity::Modified("the files changed after installation".into()),
        Err(e) => Integrity::Modified(e),
    };
    Some(Installed {
        manifest,
        dir: dir.to_path_buf(),
        enabled: state.enabled,
        granted: state.granted,
        source: state.source,
        integrity,
    })
}

/// Every installed extension, sorted by id. Folders that are not valid installs are skipped.
pub fn list(root: &Path) -> Vec<Installed> {
    let Ok(rd) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out: Vec<Installed> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .filter_map(|e| load_one(&e.path()))
        .collect();
    out.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    out
}

pub fn set_enabled(root: &Path, id: &str, enabled: bool) -> Result<(), String> {
    if !valid_id(id) {
        return Err("invalid extension id".into());
    }
    let dir = root.join(id);
    let mut state: State =
        serde_json::from_slice(&std::fs::read(state_path(&dir)).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    state.enabled = enabled;
    write_state(&dir, &state).map_err(|e| e.to_string())
}

pub fn uninstall(root: &Path, id: &str) -> Result<(), String> {
    if !valid_id(id) {
        return Err("invalid extension id".into());
    }
    std::fs::remove_dir_all(root.join(id)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::package::inspect_dir;
    use std::fs;

    fn pkg(name: &str) -> (Package, PathBuf) {
        let d = crate::package::good_extension(name);
        (inspect_dir(&d).package.expect("good package"), d)
    }

    fn root(name: &str) -> PathBuf {
        let r = std::env::temp_dir().join(format!("ext-root-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&r);
        r
    }

    #[test]
    fn installs_lists_disables_and_removes() {
        let (p, src) = pkg("inst");
        let r = root("a");
        let inst = install(&p, &r, Some("https://example.com/x")).unwrap();
        assert_eq!(inst.manifest.id, "acme.demo");
        assert!(inst.runnable() && inst.granted == [Permission::Completions]);
        assert_eq!(list(&r).len(), 1);
        assert!(inst.module_bytes().unwrap().is_some());
        set_enabled(&r, "acme.demo", false).unwrap();
        assert!(!list(&r)[0].runnable());
        // Reinstalling replaces the old version and leaves no staging folders behind.
        install(&p, &r, None).unwrap();
        let names: Vec<_> = fs::read_dir(&r)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["acme.demo"]);
        uninstall(&r, "acme.demo").unwrap();
        assert!(list(&r).is_empty());
        assert!(uninstall(&r, "../etc").is_err() && set_enabled(&r, "a/b", true).is_err());
        let _ = fs::remove_dir_all(&r);
        let _ = fs::remove_dir_all(&src);
    }

    #[test]
    fn tampering_after_install_is_detected_and_blocks_loading() {
        let (p, src) = pkg("tamper");
        let r = root("b");
        install(&p, &r, None).unwrap();
        // Swap the module for different code.
        fs::write(
            r.join("acme.demo/ext.wasm"),
            wat::parse_str(r#"(module (memory (export "memory") 1))"#).unwrap(),
        )
        .unwrap();
        let after = &list(&r)[0];
        assert!(matches!(after.integrity, Integrity::Modified(_)));
        assert!(!after.runnable());
        assert!(after.module_bytes().is_err() && after.read_text("themes/demo.json").is_err());
        // A file added after install also counts.
        let (p2, src2) = pkg("tamper2");
        install(&p2, &r, None).unwrap();
        assert_eq!(list(&r)[0].integrity, Integrity::Ok);
        fs::write(r.join("acme.demo/notes.txt"), "added later").unwrap();
        assert!(matches!(list(&r)[0].integrity, Integrity::Modified(_)));
        let _ = fs::remove_dir_all(&r);
        let _ = fs::remove_dir_all(&src);
        let _ = fs::remove_dir_all(&src2);
    }
}
