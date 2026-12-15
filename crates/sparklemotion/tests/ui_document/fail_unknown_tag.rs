#![deny(deprecated)]

use sparklemotion::html_document;

fn main() {
    // `<my-card>` is a custom element and is fine; `<card>` is not an HTML element.
    let _page = html_document! { <my-card><card>"Hi"</card></my-card> };
}
