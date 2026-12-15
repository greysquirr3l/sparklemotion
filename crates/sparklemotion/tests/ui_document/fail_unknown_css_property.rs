#![deny(deprecated)]

use sparklemotion::{css, html_document};

const THEME: &str = css!(".a { colr: teal }");

fn main() {
    let _page = html_document! {
        <style>".card { padding: 8px; bakground: white }"</style>
        <p style="margn: 0; color: red">"hi"</p>
    };
    let _ = THEME;
}
