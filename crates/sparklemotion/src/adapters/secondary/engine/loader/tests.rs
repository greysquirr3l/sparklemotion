use super::*;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn file_url(path: &Path) -> Result<ResourceUrl, Box<dyn std::error::Error>> {
    let url = Url::from_file_path(path).map_err(|()| "not an absolute path")?;
    Ok(ResourceUrl(url))
}

/// A scratch directory under the target dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "sparklemotion-loader-{name}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(super::canonical_scratch(&dir)?))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Best effort: a leftover temp directory is harmless.
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn file_loader_serves_files_under_its_root() -> TestResult {
    let dir = Scratch::new("serve")?;
    std::fs::write(dir.0.join("a.css"), b"p{}")?;
    let loader = FileLoader::new(&dir.0)?;
    assert_eq!(loader.load(&file_url(&dir.0.join("a.css"))?, None)?, b"p{}");
    Ok(())
}

#[test]
fn file_loader_refuses_dot_dot_and_absolute_escapes() -> TestResult {
    let dir = Scratch::new("escape")?;
    let root = dir.0.join("site");
    std::fs::create_dir_all(&root)?;
    std::fs::write(dir.0.join("secret.txt"), b"x")?;
    let loader = FileLoader::new(&root)?;
    let dotdot = ResourceUrl::parse(&format!("file://{}/../secret.txt", root.display()))?;
    assert!(matches!(
        loader.load(&dotdot, None),
        Err(LoadError::OutsideRoot { url: _ })
    ));
    let encoded = ResourceUrl::parse(&format!("file://{}/%2e%2e/secret.txt", root.display()))?;
    assert!(matches!(
        loader.load(&encoded, None),
        Err(LoadError::OutsideRoot { url: _ })
    ));
    assert!(matches!(
        loader.load(&file_url(&dir.0.join("secret.txt"))?, None),
        Err(LoadError::OutsideRoot { url: _ })
    ));
    Ok(())
}

#[cfg(unix)]
#[test]
fn file_loader_refuses_a_symlink_that_points_out() -> TestResult {
    let dir = Scratch::new("symlink")?;
    let root = dir.0.join("site");
    std::fs::create_dir_all(&root)?;
    std::fs::write(dir.0.join("secret.txt"), b"x")?;
    std::os::unix::fs::symlink(dir.0.join("secret.txt"), root.join("link.txt"))?;
    let loader = FileLoader::new(&root)?;
    assert!(matches!(
        loader.load(&file_url(&root.join("link.txt"))?, None),
        Err(LoadError::OutsideRoot { url: _ })
    ));
    Ok(())
}

/// Makes a FIFO. Test code only: the library never spawns a process or calls `mkfifo`.
#[cfg(unix)]
fn mkfifo(path: &Path) -> TestResult {
    use std::os::unix::ffi::OsStrExt as _;
    let c_path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    // SAFETY: `c_path` is a valid NUL-terminated string that outlives the call.
    let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    if rc == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error().into())
    }
}

#[cfg(unix)]
#[test]
fn file_loader_refuses_a_fifo_without_blocking() -> TestResult {
    let dir = Scratch::new("fifo")?;
    mkfifo(&dir.0.join("pipe"))?;
    let loader = FileLoader::new(&dir.0)?;
    let url = file_url(&dir.0.join("pipe"))?;
    // Opening a FIFO for reading waits for a writer, so a regression shows up as a hang. The
    // load runs on its own thread so the test can fail instead of hanging with it.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(loader.load(&url, None)).ok());
    // 60 s is a hang guard, not a speed check: a loaded machine must not fail it, a real hang never
    // returns.
    let result = rx
        .recv_timeout(std::time::Duration::from_secs(60))
        .map_err(|_| "the load blocked on a FIFO")?;
    assert!(
        matches!(result, Err(LoadError::InvalidPath { url: _ })),
        "{result:?}"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn file_loader_refuses_a_symlink_to_a_fifo_inside_the_root() -> TestResult {
    let dir = Scratch::new("fifo-link")?;
    mkfifo(&dir.0.join("pipe"))?;
    std::os::unix::fs::symlink(dir.0.join("pipe"), dir.0.join("alias"))?;
    let loader = FileLoader::new(&dir.0)?;
    let url = file_url(&dir.0.join("alias"))?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(loader.load(&url, None)).ok());
    let result = rx
        .recv_timeout(std::time::Duration::from_secs(60))
        .map_err(|_| "the load blocked on a FIFO")?;
    assert!(
        matches!(result, Err(LoadError::InvalidPath { url: _ })),
        "{result:?}"
    );
    Ok(())
}

#[cfg(unix)]
#[test]
fn file_loader_outside_root_errors_name_only_the_requested_url() -> TestResult {
    let dir = Scratch::new("oracle")?;
    let root = dir.0.join("site");
    let hidden = dir.0.join("hidden-target-name");
    std::fs::create_dir_all(&root)?;
    std::fs::create_dir_all(&hidden)?;
    std::fs::write(hidden.join("secret.txt"), b"x")?;
    std::os::unix::fs::symlink(hidden.join("secret.txt"), root.join("link.txt"))?;
    let loader = FileLoader::new(&root)?;
    let error = loader
        .load(&file_url(&root.join("link.txt"))?, None)
        .expect_err("outside");
    let shown = format!("{error} {error:?}");
    assert!(matches!(error, LoadError::OutsideRoot { url: _ }));
    assert!(!shown.contains("hidden-target-name"), "{shown}");

    // A path outside the root that does not exist answers like one that does, so the error
    // cannot be used to probe for files.
    let present = ResourceUrl::parse(&format!("file://{}/../secret.txt", root.display()))?;
    let absent = ResourceUrl::parse(&format!("file://{}/../nothing-here.txt", root.display()))?;
    std::fs::write(dir.0.join("secret.txt"), b"x")?;
    assert!(matches!(
        loader.load(&present, None),
        Err(LoadError::OutsideRoot { url: _ })
    ));
    assert!(matches!(
        loader.load(&absent, None),
        Err(LoadError::OutsideRoot { url: _ })
    ));
    Ok(())
}

#[test]
fn file_loader_reports_missing_wrong_scheme_and_size() -> TestResult {
    let dir = Scratch::new("errors")?;
    std::fs::write(dir.0.join("big.bin"), [0_u8; 32])?;
    let loader = FileLoader::new(&dir.0)?;
    assert!(matches!(
        loader.load(&file_url(&dir.0.join("none.css"))?, None),
        Err(LoadError::NotFound { url: _ })
    ));
    assert!(matches!(
        loader.load(&ResourceUrl::parse("embedded:///a")?, None),
        Err(LoadError::UnsupportedScheme { url: _ })
    ));
    assert!(matches!(
        loader.load(&file_url(&dir.0.join("big.bin"))?, Some(8)),
        Err(LoadError::TooLarge {
            size: 32,
            limit: 8,
            url: _
        })
    ));
    assert!(FileLoader::new(dir.0.join("missing")).is_err());
    Ok(())
}

#[test]
fn embedded_loader_serves_by_path_and_ignores_the_host() -> TestResult {
    let loader = EmbeddedLoader::new([("/app.css", b"a{}" as &'static [u8])]);
    let bytes = loader.load(&ResourceUrl::parse("embedded://anything/app.css")?, None)?;
    assert_eq!(bytes, b"a{}");
    assert!(matches!(
        loader.load(&ResourceUrl::parse("embedded:///nope.css")?, None),
        Err(LoadError::NotFound { url: _ })
    ));
    assert!(matches!(
        loader.load(&ResourceUrl::parse("embedded:///app.css")?, Some(1)),
        Err(LoadError::TooLarge {
            url: _,
            size: _,
            limit: _
        })
    ));
    Ok(())
}

#[test]
fn chain_loader_falls_through_on_unsupported_scheme_only() -> TestResult {
    let chain = ChainLoader::new()
        .with(EmbeddedLoader::new([("/a", b"1" as &'static [u8])]))
        .with(EmbeddedLoader::default());
    assert_eq!(
        chain.load(&ResourceUrl::parse("embedded:///a")?, None)?,
        b"1"
    );
    assert!(matches!(
        chain.load(&ResourceUrl::parse("file:///a")?, None),
        Err(LoadError::UnsupportedScheme { url: _ })
    ));
    Ok(())
}
