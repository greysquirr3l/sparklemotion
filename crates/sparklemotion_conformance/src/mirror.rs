//! The GPUI supply-chain mirror: the pinned `gpui-pre` family, kept as `.crate` archives so a
//! build can be reproduced when crates.io cannot serve it.
//!
//! `gpui-pre` is a third-party weekly snapshot of Zed's GPUI, published by one maintainer. The
//! crates.io rules let an owner *delete* a crate outright, not just yank it (see
//! `docs/dependency-pins.md`), so the family is mirrored locally. A mirror is only useful if it
//! is verifiable, so every archive here is checked against the SHA-256 in the committed
//! `Cargo.lock` before it is accepted.
//!
//! The mirror stores the archives cargo already downloaded, so it costs one extra copy of
//! something the machine has anyway, and it restores with `cargo` alone: a `.crate` file in the
//! registry cache is enough for cargo to unpack and compile from it.
//!
//! Cargo's *resolution* needs more than that. An offline resolve also reads the crates.io
//! index entry for each package, and that entry cannot be rebuilt from an archive, so a cache
//! restore alone does not survive the crates.io index losing the family. `scripts/restore-gpui.sh`
//! covers that case by patching crates.io with the unpacked archives, which needs no index
//! entry at all.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};

/// The family prefix of the pinned GPUI crates.
pub const FAMILY_PREFIX: &str = "gpui-pre";

/// One package entry from `Cargo.lock`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockedPackage {
    /// The package name, as it appears in `Cargo.lock`.
    pub name: String,
    /// The resolved version.
    pub version: String,
    /// The SHA-256 of the `.crate` archive, when the package came from a registry.
    pub checksum: Option<String>,
    /// The names of the packages this one depends on, as the lockfile records them.
    pub dependencies: Vec<String>,
}

impl LockedPackage {
    /// The file name cargo gives the archive in the registry cache.
    #[must_use]
    pub fn archive_name(&self) -> String {
        format!("{}-{}.crate", self.name, self.version)
    }

    /// The key this package has in the lockfile's package list.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{} {}", self.name, self.version)
    }
}

/// The packages a `Cargo.lock` pins that came from a registry, with their checksums.
///
/// # Errors
///
/// Returns an error when the lockfile cannot be parsed as TOML.
pub fn locked_packages(lockfile: &str) -> Result<BTreeMap<String, LockedPackage>> {
    let value: toml::Value = toml::from_str(lockfile).context("parsing Cargo.lock as TOML")?;
    let packages = value
        .get("package")
        .and_then(toml::Value::as_array)
        .context("Cargo.lock has no `package` array")?;

    let mut out = BTreeMap::new();
    for entry in packages {
        let Some(table) = entry.as_table() else {
            continue;
        };
        let Some(name) = table.get("name").and_then(toml::Value::as_str) else {
            continue;
        };
        let Some(version) = table.get("version").and_then(toml::Value::as_str) else {
            continue;
        };
        // Only registry packages have an archive to mirror. A path or git package has none.
        let Some(source) = table.get("source").and_then(toml::Value::as_str) else {
            continue;
        };
        if !source.starts_with("registry+") {
            continue;
        }
        let checksum = table
            .get("checksum")
            .and_then(toml::Value::as_str)
            .map(str::to_owned);
        let dependencies = table
            .get("dependencies")
            .and_then(toml::Value::as_array)
            .map_or_else(Vec::new, |deps| {
                deps.iter()
                    .filter_map(toml::Value::as_str)
                    .filter_map(|dep| dep.split_whitespace().next())
                    .map(str::to_owned)
                    .collect()
            });
        let package = LockedPackage {
            name: name.to_owned(),
            version: version.to_owned(),
            checksum,
            dependencies,
        };
        out.insert(package.key(), package);
    }
    Ok(out)
}

/// The pinned `gpui-pre` family, ordered by name.
///
/// # Errors
///
/// Returns an error when the lockfile holds no member of the family.
pub fn family(locked: &BTreeMap<String, LockedPackage>) -> Result<Vec<LockedPackage>> {
    let members: Vec<LockedPackage> = locked
        .values()
        .filter(|package| package.name.starts_with(FAMILY_PREFIX))
        .cloned()
        .collect();
    if members.is_empty() {
        bail!("Cargo.lock pins no {FAMILY_PREFIX} crate");
    }
    Ok(members)
}

/// The family members whose versions disagree with the majority.
///
/// The family pins itself exactly, so every member carries the same version. A lockfile with
/// two versions is one that a bad merge or a partial bump produced, and mirroring it would
/// spread the inconsistency, so this reports it rather than guessing which version is right.
#[must_use]
pub fn inconsistent_versions(family: &[LockedPackage]) -> Vec<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for package in family {
        *counts.entry(package.version.as_str()).or_default() += 1;
    }
    if counts.len() <= 1 {
        return Vec::new();
    }
    let mut out: Vec<String> = counts
        .into_iter()
        .map(|(version, count)| format!("{version} ({count} crates)"))
        .collect();
    out.sort();
    out
}

/// The packages the family needs, transitively, according to the lockfile.
///
/// The names come from the lockfile's own `dependencies` lists, so this is the resolved graph
/// rather than a guess from the manifests. The result is sorted and holds every name the
/// closure reaches, whether or not the lockfile pins a registry package for it.
#[must_use]
pub fn closure(family: &[LockedPackage], locked: &BTreeMap<String, LockedPackage>) -> Vec<String> {
    // The lockfile's dependency entries name a package and, when several versions of it are
    // present, the exact version in quotes. Index the packages by name so a dependency can be
    // resolved to the entry that carries it.
    let mut by_name: BTreeMap<&str, &LockedPackage> = BTreeMap::new();
    for package in locked.values() {
        by_name.entry(package.name.as_str()).or_insert(package);
    }

    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<String> = family.iter().map(|p| p.name.clone()).collect();
    while let Some(name) = stack.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some(package) = by_name.get(name.as_str()) else {
            continue;
        };
        for dependency in &package.dependencies {
            stack.push(dependency.clone());
        }
    }
    seen.into_iter().collect()
}

/// The SHA-256 of a file, as cargo records it in `Cargo.lock`.
///
/// # Errors
///
/// Returns an error when the file cannot be read.
pub fn sha256_file(path: &Path) -> Result<String> {
    use sha2::Digest as _;
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let digest = sha2::Sha256::digest(&bytes);
    Ok(digest.iter().fold(String::new(), |mut hex, byte| {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
        hex
    }))
}

/// Checks an archive against the checksum the lockfile records for it.
///
/// # Errors
///
/// Returns an error when the file is missing, and when the checksum disagrees.
pub fn verify_archive(package: &LockedPackage, path: &Path) -> Result<()> {
    let Some(expected) = package.checksum.as_deref() else {
        bail!(
            "Cargo.lock records no checksum for {} {}",
            package.name,
            package.version
        );
    };
    if !path.is_file() {
        bail!("{} is missing", path.display());
    }
    let actual = sha256_file(path)?;
    if actual != expected {
        bail!(
            "{} does not match the checksum in Cargo.lock: expected {expected}, got {actual}",
            path.display()
        );
    }
    Ok(())
}

/// Where the mirror keeps its archives.
#[must_use]
pub fn mirror_dir(root: &Path) -> PathBuf {
    root.join("mirror/gpui-pre")
}

/// The directories cargo keeps downloaded archives in.
///
/// # Errors
///
/// Returns an error when neither `CARGO_HOME` nor `HOME` is set, so the cargo
/// home directory cannot be found.
pub fn registry_cache_dirs() -> Result<Vec<PathBuf>> {
    let home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cargo")))
        .context("neither CARGO_HOME nor HOME is set")?;
    let cache = home.join("registry/cache");
    let mut dirs = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&cache) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                dirs.push(entry.path());
            }
        }
    }
    dirs.sort();
    Ok(dirs)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCKFILE: &str = r#"
version = 3

[[package]]
name = "gpui-pre"
version = "0.3.15"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaaa"
dependencies = [
 "gpui-pre-util",
 "serde",
]

[[package]]
name = "gpui-pre-util"
version = "0.3.15"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "bbbb"

[[package]]
name = "serde"
version = "1.0.229"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "cccc"
dependencies = [
 "serde_core 1.0.229",
]

[[package]]
name = "sparklemotion"
version = "0.1.0"
dependencies = [
 "gpui-pre",
]
"#;

    #[test]
    fn reads_registry_packages_with_their_checksums() {
        let locked = locked_packages(LOCKFILE).expect("the lockfile parses");
        assert_eq!(
            locked.len(),
            3,
            "the path package is not a registry package"
        );
        let gpui = locked.get("gpui-pre 0.3.15").expect("the family is pinned");
        assert_eq!(gpui.checksum.as_deref(), Some("aaaa"));
        assert_eq!(gpui.dependencies, ["gpui-pre-util", "serde"]);
    }

    #[test]
    fn a_dependency_with_a_version_keeps_only_the_name() {
        let locked = locked_packages(LOCKFILE).expect("the lockfile parses");
        let serde = locked.get("serde 1.0.229").expect("serde is pinned");
        assert_eq!(serde.dependencies, ["serde_core"]);
    }

    #[test]
    fn the_family_is_every_pinned_member() {
        let locked = locked_packages(LOCKFILE).expect("the lockfile parses");
        let family = family(&locked).expect("the family is pinned");
        let names: Vec<&str> = family.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["gpui-pre", "gpui-pre-util"]);
    }

    #[test]
    fn a_lockfile_without_the_family_is_an_error() {
        let locked = locked_packages(
            r#"
[[package]]
name = "serde"
version = "1.0.229"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "cccc"
"#,
        )
        .expect("the lockfile parses");
        assert!(family(&locked).is_err());
    }

    #[test]
    fn one_version_across_the_family_is_consistent() {
        let locked = locked_packages(LOCKFILE).expect("the lockfile parses");
        let family = family(&locked).expect("the family is pinned");
        assert_eq!(inconsistent_versions(&family), Vec::<String>::new());
    }

    #[test]
    fn two_versions_across_the_family_are_reported() {
        let mixed = r#"
[[package]]
name = "gpui-pre"
version = "0.3.15"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaaa"

[[package]]
name = "gpui-pre-util"
version = "0.3.14"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "bbbb"
"#;
        let locked = locked_packages(mixed).expect("the lockfile parses");
        let family = family(&locked).expect("the family is pinned");
        let versions = inconsistent_versions(&family);
        assert_eq!(versions.len(), 2);
        assert!(versions.iter().any(|v| v.starts_with("0.3.14")));
        assert!(versions.iter().any(|v| v.starts_with("0.3.15")));
    }

    #[test]
    fn the_closure_reaches_the_transitive_packages() {
        let locked = locked_packages(LOCKFILE).expect("the lockfile parses");
        let family = family(&locked).expect("the family is pinned");
        let closure = closure(&family, &locked);
        assert!(closure.contains(&"gpui-pre".to_owned()));
        assert!(closure.contains(&"serde".to_owned()));
        assert!(closure.contains(&"serde_core".to_owned()));
    }

    #[test]
    fn the_closure_stops_on_a_cycle() {
        let cyclic = r#"
[[package]]
name = "gpui-pre"
version = "0.3.15"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "aaaa"
dependencies = [
 "gpui-pre-util",
]

[[package]]
name = "gpui-pre-util"
version = "0.3.15"
source = "registry+https://github.com/rust-lang/crates.io-index"
checksum = "bbbb"
dependencies = [
 "gpui-pre",
]
"#;
        let locked = locked_packages(cyclic).expect("the lockfile parses");
        let family = family(&locked).expect("the family is pinned");
        let closure = closure(&family, &locked);
        assert_eq!(closure.len(), 2);
    }

    #[test]
    fn an_archive_that_matches_the_lockfile_verifies() {
        let locked = locked_packages(LOCKFILE).expect("the lockfile parses");
        let package = locked.get("gpui-pre-util 0.3.15").expect("it is pinned");
        let dir = std::env::temp_dir().join("sparklemotion-mirror-test-verifies");
        std::fs::create_dir_all(&dir).expect("the temp dir is created");
        let path = dir.join("gpui-pre-util-0.3.15.crate");
        std::fs::write(&path, b"bbbb").expect("the archive is written");
        let actual = sha256_file(&path).expect("the file hashes");
        let mut package = package.clone();
        package.checksum = Some(actual);
        verify_archive(&package, &path).expect("the checksum matches");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn an_archive_that_differs_from_the_lockfile_is_rejected() {
        let locked = locked_packages(LOCKFILE).expect("the lockfile parses");
        let package = locked.get("gpui-pre-util 0.3.15").expect("it is pinned");
        let dir = std::env::temp_dir().join("sparklemotion-mirror-test-differs");
        std::fs::create_dir_all(&dir).expect("the temp dir is created");
        let path = dir.join("gpui-pre-util-0.3.15.crate");
        std::fs::write(&path, b"not the expected bytes").expect("the archive is written");
        assert!(verify_archive(package, &path).is_err());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn a_missing_archive_is_rejected() {
        let locked = locked_packages(LOCKFILE).expect("the lockfile parses");
        let package = locked.get("gpui-pre-util 0.3.15").expect("it is pinned");
        let path = std::env::temp_dir().join("sparklemotion-mirror-test-absent.crate");
        assert!(verify_archive(package, &path).is_err());
    }
}
