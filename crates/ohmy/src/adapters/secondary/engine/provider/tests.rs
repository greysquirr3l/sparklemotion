use super::*;
use crate::adapters::secondary::engine::EmbeddedLoader;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn provider(
    loader: Option<Arc<dyn ResourceLoader>>,
    limits: Limits,
    errors: &ErrorSink,
) -> LoaderNetProvider {
    LoaderNetProvider::new(
        loader,
        limits,
        Arc::clone(errors),
        Arc::default(),
        None,
        Arc::default(),
        FontSink::default(),
    )
}

#[test]
fn only_truetype_and_opentype_bytes_count_as_fonts() {
    assert!(is_font(&[0, 1, 0, 0, 9]));
    assert!(is_font(b"OTTO...."));
    assert!(is_font(b"ttcf...."));
    assert!(!is_font(b"wOF2...."), "WOFF2 needs decoding first");
    assert!(!is_font(b"\x89PNG"));
    assert!(!is_font(b"OT"));
}

fn embedded(
    files: impl IntoIterator<Item = (&'static str, &'static [u8])>,
) -> Arc<dyn ResourceLoader> {
    Arc::new(EmbeddedLoader::new(files))
}

#[test]
fn net_provider_refuses_network_schemes_before_the_loader() {
    let p = provider(Some(embedded([])), Limits::default(), &ErrorSink::default());
    let result = Url::parse("https://example.com/a.css").map(|u| p.load(&u));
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

fn kept(errors: &ErrorSink) -> Vec<LoadError> {
    errors.lock().unwrap_or_else(PoisonError::into_inner).take()
}

#[test]
fn a_failed_image_or_font_is_answered_with_empty_bytes_and_a_typed_error() -> TestResult {
    let errors = ErrorSink::default();
    let p = provider(
        Some(embedded([("/ok.png", b"png" as &'static [u8])])),
        Limits::default(),
        &errors,
    );
    assert_eq!(
        fetch(&p, "embedded://app/missing.png")?,
        [("embedded://app/missing.png".to_owned(), 0)]
    );
    assert_eq!(
        fetch(&p, "embedded://app/missing.woff2")?,
        [("embedded://app/missing.woff2".to_owned(), 0)]
    );
    assert_eq!(
        fetch(&p, "https://example.com/font.woff2")?,
        [("https://example.com/font.woff2".to_owned(), 0)]
    );
    assert_eq!(
        fetch(&p, "embedded://app/ok.png")?,
        [("embedded://app/ok.png".to_owned(), 3)],
        "a resource that loads keeps its bytes"
    );
    assert_eq!(
        kept(&errors),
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
    let p = provider(None, Limits::default(), &errors);
    let extra = 40;
    for i in 0..DEFAULT_RECORDED_ERRORS + extra {
        fetch(&p, &format!("embedded://app/{i}.png"))?;
    }
    let list = kept(&errors);
    assert_eq!(list.len(), DEFAULT_RECORDED_ERRORS + 1);
    assert!(matches!(list.first(), Some(LoadError::NoLoader { .. })));
    assert_eq!(list.last(), Some(&LoadError::Overflow { dropped: extra }));
    assert!(
        kept(&errors).is_empty(),
        "taking resets the log and the count"
    );
    Ok(())
}

#[test]
fn the_error_cap_is_a_limit_and_a_repeated_failure_is_logged_once() -> TestResult {
    let errors = Arc::new(Mutex::new(ErrorLog::with_capacity(2)));
    let p = provider(None, Limits::default(), &errors);
    for _ in 0..3 {
        fetch(&p, "embedded://app/same.png")?;
    }
    assert_eq!(kept(&errors).len(), 1, "the same failure is kept once");
    for i in 0..5 {
        fetch(&p, &format!("embedded://app/{i}.png"))?;
    }
    let list = kept(&errors);
    assert_eq!(list.len(), 3, "two kept and the overflow marker: {list:?}");
    assert_eq!(list.last(), Some(&LoadError::Overflow { dropped: 3 }));
    Ok(())
}

#[test]
fn script_urls_never_reach_a_loader() -> TestResult {
    struct Spy(Arc<Mutex<Vec<String>>>);
    impl ResourceLoader for Spy {
        fn load(&self, url: &ResourceUrl, _max: Option<usize>) -> Result<Vec<u8>, LoadError> {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(url.as_str().to_owned());
            Ok(Vec::new())
        }
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let errors = ErrorSink::default();
    let p = provider(
        Some(Arc::new(Spy(Arc::clone(&seen)))),
        Limits::default(),
        &errors,
    );
    fetch(&p, "javascript:alert(1)")?;
    fetch(&p, "JaVaScRiPt:alert(1)")?;
    fetch(&p, "vbscript:msgbox")?;
    assert!(
        seen.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty(),
        "the loader was not called"
    );
    assert!(
        kept(&errors)
            .iter()
            .all(|e| matches!(e, LoadError::ScriptUrl { .. }))
    );
    Ok(())
}

#[test]
fn data_urls_are_decoded_in_place_within_their_size_cap() -> TestResult {
    let errors = ErrorSink::default();
    let limits = Limits::default().with_limit(LimitKind::DataUrlBytes, 40);
    let p = provider(None, limits, &errors);
    assert_eq!(
        fetch(&p, "data:text/plain;base64,aGVsbG8=")?,
        [("data:text/plain;base64,aGVsbG8=".to_owned(), 5)]
    );
    assert_eq!(
        fetch(&p, "data:text/css,a%7Bcolor:red%7D")?,
        [("data:text/css,a%7Bcolor:red%7D".to_owned(), 12)]
    );
    assert_eq!(kept(&errors), []);
    let long = format!("data:text/plain,{}", "a".repeat(30));
    assert_eq!(fetch(&p, &long)?, [(long.clone(), 0)]);
    assert!(matches!(
        kept(&errors).as_slice(),
        [LoadError::LimitExceeded {
            limit: LimitKind::DataUrlBytes,
            max: 40,
            ..
        }]
    ));
    fetch(&p, "data:text/plain;base64,@@@")?;
    fetch(&p, "data:no-comma")?;
    assert!(
        kept(&errors)
            .iter()
            .all(|e| matches!(e, LoadError::InvalidPath { .. }))
    );
    Ok(())
}

#[test]
fn a_long_url_is_shortened_in_the_error() -> TestResult {
    let errors = ErrorSink::default();
    let p = provider(None, Limits::default(), &errors);
    fetch(&p, &format!("embedded://app/{}.png", "x".repeat(5000)))?;
    let list = kept(&errors);
    assert!(
        matches!(list.as_slice(), [LoadError::NoLoader { url }] if url.len() < 300 && url.ends_with("...")),
        "{list:?}"
    );
    Ok(())
}
