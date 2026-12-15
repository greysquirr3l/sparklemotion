//! Path traversal, script URLs and foreign schemes are refused, at the loader and through a
//! whole document.

use std::path::PathBuf;

use blitz_traits::net::Url;
use proptest::prelude::*;
use proptest::test_runner::TestRunner;

use crate::adapters::secondary::engine::{
    EngineDocument, EngineOptions, FileLoader, LoadError, ResourceLoader, ResourceUrl,
};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const INSIDE: &[u8] = b"inside";
const SECRET: &[u8] = b"secret";

/// A directory under the system temp dir, removed on drop.
///
/// ```text
/// <scratch>/secret.txt         outside the served directory
/// <scratch>/site/inside.txt    served
/// <scratch>/site/sub/inside.txt
/// ```
struct Fixture {
    scratch: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "sparklemotion-hardening-{name}-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(dir.join("site/sub"))?;
        let scratch = crate::adapters::secondary::engine::loader::canonical_scratch(&dir)?;
        std::fs::write(scratch.join("secret.txt"), SECRET)?;
        std::fs::write(scratch.join("site/inside.txt"), INSIDE)?;
        std::fs::write(scratch.join("site/sub/inside.txt"), INSIDE)?;
        Ok(Self { scratch })
    }

    fn site(&self) -> PathBuf {
        self.scratch.join("site")
    }

    fn loader(&self) -> Result<FileLoader, LoadError> {
        FileLoader::new(self.site())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // Best effort: a leftover temp directory is harmless.
        std::fs::remove_dir_all(&self.scratch).ok();
    }
}

fn load(loader: &FileLoader, url: &str) -> Result<Vec<u8>, LoadError> {
    loader.load(&ResourceUrl::parse(url)?, None)
}

fn site_url(fixture: &Fixture, tail: &str) -> String {
    format!("file://{}/{tail}", fixture.site().display())
}

fn refused(result: &Result<Vec<u8>, LoadError>) -> bool {
    matches!(
        result,
        Err(LoadError::OutsideRoot { url: _ }
            | LoadError::NotFound { url: _ }
            | LoadError::InvalidPath { url: _ }
            | LoadError::Io { url: _, kind: _ }
            | LoadError::UnsupportedScheme { url: _ }
            | LoadError::ScriptUrl { url: _ })
    )
}

#[test]
fn hardening_traversal_dot_dot_in_every_encoding_is_refused() -> TestResult {
    let fixture = Fixture::new("encodings")?;
    let loader = fixture.loader()?;
    assert_eq!(load(&loader, &site_url(&fixture, "inside.txt"))?, INSIDE);
    assert_eq!(
        load(&loader, &site_url(&fixture, "sub/../inside.txt"))?,
        INSIDE,
        "inside stays inside"
    );
    for tail in [
        "../secret.txt",
        "sub/../../secret.txt",
        "%2e%2e/secret.txt",
        "%2E%2E/secret.txt",
        ".%2e/secret.txt",
        "..%2fsecret.txt",
        "..%2Fsecret.txt",
        "%2e%2e%2fsecret.txt",
        "./../secret.txt",
        "sub/%2e%2e/%2e%2e/secret.txt",
        "....//secret.txt",
        "..;/secret.txt",
        "../site/../secret.txt",
    ] {
        let result = load(&loader, &site_url(&fixture, tail));
        assert!(
            !matches!(&result, Ok(bytes) if bytes == SECRET),
            "{tail} served the secret"
        );
        assert!(
            refused(&result) || result.as_deref() == Ok(INSIDE),
            "{tail}: {result:?}"
        );
    }
    let outside = load(&loader, &site_url(&fixture, "../secret.txt"));
    assert!(
        matches!(outside, Err(LoadError::OutsideRoot { url: _ })),
        "{outside:?}"
    );
    Ok(())
}

#[test]
fn hardening_traversal_double_encoding_and_backslashes_are_plain_file_names() -> TestResult {
    let fixture = Fixture::new("literal")?;
    let loader = fixture.loader()?;
    // `%252e%252e` decodes once to the text `%2e%2e`, which is a file name, not a parent.
    for tail in [
        "%252e%252e/secret.txt",
        "..%5csecret.txt",
        "..\\secret.txt",
        "%2e%2e%5csecret.txt",
    ] {
        let result = load(&loader, &site_url(&fixture, tail));
        assert!(
            matches!(
                result,
                Err(LoadError::NotFound { url: _ }
                    | LoadError::OutsideRoot { url: _ }
                    | LoadError::InvalidPath { url: _ })
            ),
            "{tail}: {result:?}"
        );
    }
    Ok(())
}

#[test]
fn hardening_traversal_absolute_paths_and_other_hosts_are_refused() -> TestResult {
    let fixture = Fixture::new("absolute")?;
    let loader = fixture.loader()?;
    let secret = format!("file://{}", fixture.scratch.join("secret.txt").display());
    assert!(matches!(
        load(&loader, &secret),
        Err(LoadError::OutsideRoot { url: _ })
    ));
    let hosts = if cfg!(windows) {
        "file:///C:/Windows/win.ini"
    } else {
        "file:///etc/hosts"
    };
    assert!(refused(&load(&loader, hosts)));
    assert!(refused(&load(
        &loader,
        "file://evil.example/share/secret.txt"
    )));
    assert!(refused(&load(
        &loader,
        &site_url(&fixture, "%00secret.txt")
    )));
    assert!(refused(&load(
        &loader,
        &site_url(&fixture, "inside.txt%00.png")
    )));
    // A directory is not a resource, whether it is inside or outside.
    assert!(refused(&load(&loader, &site_url(&fixture, "sub"))));
    assert!(refused(&load(&loader, &site_url(&fixture, ""))));
    Ok(())
}

#[cfg(unix)]
#[test]
fn hardening_traversal_symlinks_out_of_the_base_are_refused() -> TestResult {
    use std::os::unix::fs::symlink;

    let fixture = Fixture::new("symlinks")?;
    let site = fixture.site();
    symlink(fixture.scratch.join("secret.txt"), site.join("file-link"))?;
    symlink(&fixture.scratch, site.join("dir-link"))?;
    symlink("../secret.txt", site.join("relative-link"))?;
    symlink("inside.txt", site.join("inner-link"))?;
    symlink("nowhere", site.join("dangling"))?;
    symlink("loop-b", site.join("loop-a"))?;
    symlink("loop-a", site.join("loop-b"))?;
    let loader = fixture.loader()?;
    for tail in [
        "file-link",
        "dir-link/secret.txt",
        "relative-link",
        "dir-link/site/../secret.txt",
    ] {
        let result = load(&loader, &site_url(&fixture, tail));
        assert!(
            matches!(result, Err(LoadError::OutsideRoot { url: _ })),
            "{tail}: {result:?}"
        );
    }
    assert_eq!(
        load(&loader, &site_url(&fixture, "inner-link"))?,
        INSIDE,
        "a link that stays inside works"
    );
    for tail in ["dangling", "loop-a"] {
        assert!(refused(&load(&loader, &site_url(&fixture, tail))), "{tail}");
    }
    Ok(())
}

#[test]
fn hardening_traversal_a_base_that_is_itself_reached_through_a_link_is_canonicalised() -> TestResult
{
    let fixture = Fixture::new("base")?;
    #[cfg(unix)]
    {
        let alias = fixture.scratch.join("alias");
        std::os::unix::fs::symlink(fixture.site(), &alias)?;
        let loader = FileLoader::new(&alias)?;
        assert_eq!(loader.root(), fixture.site());
        assert_eq!(load(&loader, &site_url(&fixture, "inside.txt"))?, INSIDE);
    }
    assert!(FileLoader::new(fixture.scratch.join("missing")).is_err());
    Ok(())
}

#[test]
fn hardening_traversal_script_and_foreign_schemes_do_not_become_resource_urls() {
    for text in [
        "javascript:alert(1)",
        "JAVASCRIPT:alert(1)",
        "  javascript:alert(1)",
        "java\tscript:alert(1)",
        "vbscript:msgbox(1)",
    ] {
        assert!(
            matches!(
                ResourceUrl::parse(text),
                Err(LoadError::ScriptUrl { url: _ })
            ),
            "{text:?} -> {:?}",
            ResourceUrl::parse(text)
        );
    }
    assert!(matches!(
        ResourceUrl::parse("not a url"),
        Err(LoadError::InvalidPath { url: _ })
    ));
    assert!(matches!(
        ResourceUrl::parse("/etc/passwd"),
        Err(LoadError::InvalidPath { url: _ })
    ));
    // The file loader serves only `file:`; other schemes fall through to the next loader.
    let dir = std::env::temp_dir();
    if let Ok(loader) = FileLoader::new(dir) {
        for text in [
            "http://example.com/a",
            "ftp://example.com/a",
            "blob:abc",
            "about:blank",
            "chrome://x",
        ] {
            let result = ResourceUrl::parse(text).map(|u| loader.load(&u, None));
            assert!(
                matches!(result, Ok(Err(LoadError::UnsupportedScheme { url: _ }))),
                "{text}: {result:?}"
            );
        }
    }
}

fn parse_with_site(
    fixture: &Fixture,
    html: &str,
) -> Result<EngineDocument, Box<dyn std::error::Error>> {
    let base = Url::from_file_path(fixture.site().join("index.html")).map_err(|()| "base")?;
    let options = EngineOptions::default()
        .with_base_url(base.as_str())
        .with_loader(fixture.loader()?);
    let mut doc = EngineDocument::from_html(html, options)?;
    doc.resolve(0.0).expect("resolve");
    Ok(doc)
}

#[test]
fn hardening_traversal_a_document_cannot_pull_in_a_file_outside_the_base() -> TestResult {
    let fixture = Fixture::new("document")?;
    std::fs::write(fixture.scratch.join("evil.css"), "#a{height:99px}")?;
    std::fs::write(fixture.site().join("good.css"), "#a{height:11px}")?;
    let secret_url = format!("file://{}", fixture.scratch.join("evil.css").display());
    let html = format!(
        "<head><link rel=stylesheet href='../evil.css'>\
         <link rel=stylesheet href='{secret_url}'>\
         <link rel=stylesheet href='%2e%2e/evil.css'>\
         <link rel=stylesheet href='javascript:alert(1)'>\
         <link rel=stylesheet href=good.css></head>\
         <body><div id=a></div><img src='../secret.txt'><img src='{secret_url}'></body>"
    );
    let doc = parse_with_site(&fixture, &html)?;
    let a = doc.element_by_id("a").ok_or("no #a")?;
    assert_eq!(
        doc.rect_of(a)?.size.height.0,
        11.0,
        "only the file inside the base applied"
    );
    let errors = doc.take_resource_errors();
    let outside = errors
        .iter()
        .filter(|e| matches!(e, LoadError::OutsideRoot { url: _ }))
        .count();
    // The three spellings of evil.css resolve to one path, and the log keeps one entry for it.
    assert_eq!(outside, 2, "{errors:?}");
    assert!(
        errors
            .iter()
            .any(|e| matches!(e, LoadError::ScriptUrl { url: _ })),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .all(|e| !matches!(e, LoadError::Io { url: _, kind: _ })),
        "refused before any read: {errors:?}"
    );
    Ok(())
}

fn segment() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("..".to_owned()),
        Just(".".to_owned()),
        Just("%2e%2e".to_owned()),
        Just("%2E".to_owned()),
        Just("%2f".to_owned()),
        Just("%5c".to_owned()),
        Just("%00".to_owned()),
        Just("%252e%252e".to_owned()),
        Just("\\".to_owned()),
        Just("sub".to_owned()),
        Just("site".to_owned()),
        Just("inside.txt".to_owned()),
        Just("secret.txt".to_owned()),
        Just("file-link".to_owned()),
        "[a-z./%]{0,6}",
    ]
}

#[test]
fn hardening_traversal_no_generated_path_reads_a_file_outside_the_base() -> TestResult {
    let fixture = Fixture::new("property")?;
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        fixture.scratch.join("secret.txt"),
        fixture.site().join("file-link"),
    )?;
    let loader = fixture.loader()?;
    let strategy = prop::collection::vec((segment(), prop::bool::ANY), 1..8);
    let mut runner = TestRunner::default();
    runner
        .run(&strategy, |parts| {
            let mut tail = String::new();
            for (part, slash) in parts {
                tail.push_str(&part);
                if slash {
                    tail.push('/');
                }
            }
            let url = site_url(&fixture, &tail);
            if let Ok(parsed) = ResourceUrl::parse(&url)
                && let Ok(bytes) = loader.load(&parsed, None)
            {
                prop_assert_eq!(bytes.as_slice(), INSIDE, "{} served the wrong file", url);
            }
            Ok(())
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[test]
fn hardening_traversal_the_loader_never_returns_more_than_it_was_allowed() -> TestResult {
    let fixture = Fixture::new("bytes")?;
    std::fs::write(fixture.site().join("big.bin"), vec![0_u8; 4096])?;
    let loader = fixture.loader()?;
    let url = ResourceUrl::parse(&site_url(&fixture, "big.bin"))?;
    assert_eq!(loader.load(&url, Some(4096))?.len(), 4096);
    assert!(matches!(
        loader.load(&url, Some(4095)),
        Err(LoadError::TooLarge {
            url: _,
            size: _,
            limit: _
        })
    ));
    Ok(())
}
