//! Mirrors the pinned `gpui-pre` family so a build survives crates.io losing it.
//!
//! ```text
//! cargo run -p sparklemotion_conformance --bin mirror_gpui -- sync
//! cargo run -p sparklemotion_conformance --bin mirror_gpui -- verify
//! cargo run -p sparklemotion_conformance --bin mirror_gpui -- restore
//! ```
//!
//! `sync` copies the archives the lockfile pins into `mirror/gpui-pre/`, downloading any that
//! are missing, and checks every one against the SHA-256 in `Cargo.lock`. `verify` checks the
//! mirror against the lockfile without touching the network. `restore` copies the mirrored
//! archives into cargo's registry cache, which is enough for cargo to unpack and compile them
//! offline.
//!
//! Restoring into the registry cache is not enough on its own: cargo's offline resolution also
//! needs the crates.io index entry for each package, and that entry cannot be rebuilt from an
//! archive. `scripts/restore-gpui.sh` covers that case, by unpacking the archives and patching
//! crates.io with them. It is a shell script rather than a subcommand here because this crate
//! depends on `gpui-pre`, so it cannot be built in the situation the restore path exists for.
//!
//! The mirror lives outside git (`.gitignore`: `mirror/`), because it holds third-party
//! archives that cargo verifies by checksum anyway. What the repository keeps is the
//! lockfile, and the lockfile is what makes the mirror verifiable.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context as _, Result, bail};
use sparklemotion_conformance::mirror::{
    self, LockedPackage, family, inconsistent_versions, locked_packages, verify_archive,
};

/// The workspace root, which holds `Cargo.lock` and the mirror.
fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// The lockfile's packages, keyed as the lockfile keys them.
fn locked() -> Result<std::collections::BTreeMap<String, LockedPackage>> {
    let path = workspace_root().join("Cargo.lock");
    let text =
        std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    locked_packages(&text)
}

/// The archive for a package, in the cargo registry cache.
fn cached_archive(package: &LockedPackage) -> Result<Option<PathBuf>> {
    for dir in mirror::registry_cache_dirs()? {
        let path = dir.join(package.archive_name());
        if path.is_file() {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

/// Downloads an archive from crates.io into `destination`.
fn download(package: &LockedPackage, destination: &Path) -> Result<()> {
    let url = format!(
        "https://static.crates.io/crates/{}/{}-{}.crate",
        package.name, package.name, package.version
    );
    let status = Command::new("curl")
        .args([
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--output",
        ])
        .arg(destination)
        .arg(&url)
        .status()
        .with_context(|| format!("running curl for {url}"))?;
    if !status.success() {
        bail!("could not download {url}");
    }
    Ok(())
}

/// Reports what a sync or verify would do, and does it.
fn sync_or_verify(verify_only: bool) -> Result<()> {
    let root = workspace_root();
    let locked = locked()?;
    let family = family(&locked)?;

    let inconsistent = inconsistent_versions(&family);
    if !inconsistent.is_empty() {
        bail!(
            "Cargo.lock pins the gpui-pre family at more than one version ({}); \
             resolve the lockfile before mirroring",
            inconsistent.join(", ")
        );
    }

    let mirror_dir = mirror::mirror_dir(&root);
    let mut fetched = 0_usize;
    let mut copied = 0_usize;
    let mut missing = Vec::new();

    for package in &family {
        let destination = mirror_dir.join(package.archive_name());
        if destination.is_file() {
            verify_archive(package, &destination)?;
            copied += 1;
            continue;
        }
        if verify_only {
            missing.push(package.archive_name());
            continue;
        }
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if let Some(cached) = cached_archive(package)? {
            std::fs::copy(&cached, &destination).with_context(|| {
                format!("copying {} to {}", cached.display(), destination.display())
            })?;
            verify_archive(package, &destination)?;
            copied += 1;
        } else {
            download(package, &destination)?;
            verify_archive(package, &destination)?;
            fetched += 1;
        }
    }

    if !missing.is_empty() {
        bail!(
            "{} mirrored archives are missing: {}; run `sync` to fetch them",
            missing.len(),
            missing.join(", ")
        );
    }

    println!(
        "{} archives verified in {} ({copied} already present, {fetched} downloaded)",
        family.len(),
        mirror_dir.display()
    );
    Ok(())
}

/// Copies the mirrored archives into cargo's registry cache.
fn restore() -> Result<()> {
    let root = workspace_root();
    let locked = locked()?;
    let family = family(&locked)?;
    let mirror_dir = mirror::mirror_dir(&root);

    let cache_dirs = mirror::registry_cache_dirs()?;
    let Some(cache) = cache_dirs.first() else {
        bail!("cargo's registry cache directory does not exist yet");
    };

    let mut restored = 0_usize;
    for package in &family {
        let source = mirror_dir.join(package.archive_name());
        if !source.is_file() {
            bail!("{} is not mirrored; run `sync` first", source.display());
        }
        verify_archive(package, &source)?;
        let destination = cache.join(package.archive_name());
        if destination.is_file() {
            verify_archive(package, &destination)?;
            continue;
        }
        std::fs::copy(&source, &destination).with_context(|| {
            format!("copying {} to {}", source.display(), destination.display())
        })?;
        restored += 1;
    }

    println!("{} archives restored into {}", restored, cache.display());
    println!(
        "the crates.io index entry for each package is still needed to resolve the family; \
         run scripts/restore-gpui.sh for a restore that needs no index"
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let Some(command) = args.next() else {
        bail!("usage: mirror_gpui <sync|verify|restore>");
    };
    match command.as_str() {
        "sync" => sync_or_verify(false),
        "verify" => sync_or_verify(true),
        "restore" => restore(),
        other => bail!("unknown command `{other}`; expected sync, verify or restore"),
    }
}
