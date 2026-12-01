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
        let dir = std::env::temp_dir().join(format!("ohmy-loader-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        Ok(Self(std::fs::canonicalize(dir)?))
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
        Err(LoadError::OutsideRoot { .. })
    ));
    let encoded = ResourceUrl::parse(&format!("file://{}/%2e%2e/secret.txt", root.display()))?;
    assert!(matches!(
        loader.load(&encoded, None),
        Err(LoadError::OutsideRoot { .. })
    ));
    assert!(matches!(
        loader.load(&file_url(&dir.0.join("secret.txt"))?, None),
        Err(LoadError::OutsideRoot { .. })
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
        Err(LoadError::OutsideRoot { .. })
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
        Err(LoadError::NotFound { .. })
    ));
    assert!(matches!(
        loader.load(&ResourceUrl::parse("embedded:///a")?, None),
        Err(LoadError::UnsupportedScheme { .. })
    ));
    assert!(matches!(
        loader.load(&file_url(&dir.0.join("big.bin"))?, Some(8)),
        Err(LoadError::TooLarge {
            size: 32,
            limit: 8,
            ..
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
        Err(LoadError::NotFound { .. })
    ));
    assert!(matches!(
        loader.load(&ResourceUrl::parse("embedded:///app.css")?, Some(1)),
        Err(LoadError::TooLarge { .. })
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
        Err(LoadError::UnsupportedScheme { .. })
    ));
    Ok(())
}

#[test]
fn net_provider_refuses_network_schemes_before_the_loader() {
    let provider = LoaderNetProvider::new(
        Some(Arc::new(EmbeddedLoader::default())),
        None,
        ErrorSink::default(),
    );
    let result = Url::parse("https://example.com/a.css").map(|u| provider.load(&u));
    assert!(matches!(result, Ok(Err(LoadError::NetworkDisabled { .. }))));
}

/// Records what the provider answers a fetch with.
struct Capture(Arc<Mutex<Vec<(String, usize)>>>);

impl NetHandler for Capture {
    fn bytes(self: Box<Self>, resolved_url: String, bytes: Bytes) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((resolved_url, bytes.len()));
    }
}

fn fetch(
    provider: &LoaderNetProvider,
    url: &str,
) -> Result<Vec<(String, usize)>, Box<dyn std::error::Error>> {
    let answers = Arc::new(Mutex::new(Vec::new()));
    provider.fetch(
        0,
        Request::get(Url::parse(url)?),
        Box::new(Capture(Arc::clone(&answers))),
    );
    let seen = answers
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    Ok(seen)
}

#[test]
fn a_failed_image_or_font_is_answered_with_empty_bytes_and_a_typed_error() -> TestResult {
    let errors = ErrorSink::default();
    let provider = LoaderNetProvider::new(
        Some(Arc::new(EmbeddedLoader::new([(
            "/ok.png",
            b"png" as &'static [u8],
        )]))),
        None,
        Arc::clone(&errors),
    );
    assert_eq!(
        fetch(&provider, "embedded://app/missing.png")?,
        [("embedded://app/missing.png".to_owned(), 0)]
    );
    assert_eq!(
        fetch(&provider, "embedded://app/missing.woff2")?,
        [("embedded://app/missing.woff2".to_owned(), 0)]
    );
    assert_eq!(
        fetch(&provider, "https://example.com/font.woff2")?,
        [("https://example.com/font.woff2".to_owned(), 0)]
    );
    assert_eq!(
        fetch(&provider, "embedded://app/ok.png")?,
        [("embedded://app/ok.png".to_owned(), 3)],
        "a resource that loads keeps its bytes"
    );
    let kept = errors.lock().unwrap_or_else(PoisonError::into_inner).take();
    assert_eq!(
        kept,
        [
            LoadError::NotFound {
                url: "embedded://app/missing.png".to_owned()
            },
            LoadError::NotFound {
                url: "embedded://app/missing.woff2".to_owned()
            },
            LoadError::NetworkDisabled {
                url: "https://example.com/font.woff2".to_owned()
            },
        ]
    );
    Ok(())
}

#[test]
fn the_error_sink_keeps_a_bounded_list_and_counts_the_rest() -> TestResult {
    let errors = ErrorSink::default();
    let provider = LoaderNetProvider::new(None, None, Arc::clone(&errors));
    let extra = 40;
    for i in 0..MAX_RECORDED_ERRORS + extra {
        fetch(&provider, &format!("embedded://app/{i}.png"))?;
    }
    let kept = errors.lock().unwrap_or_else(PoisonError::into_inner).take();
    assert_eq!(kept.len(), MAX_RECORDED_ERRORS + 1);
    assert!(matches!(kept[0], LoadError::NoLoader { .. }));
    assert_eq!(kept.last(), Some(&LoadError::Overflow { dropped: extra }));
    let again = errors.lock().unwrap_or_else(PoisonError::into_inner).take();
    assert!(again.is_empty(), "taking resets the log and the count");
    Ok(())
}
