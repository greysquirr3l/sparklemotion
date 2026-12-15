#![deny(warnings)]

use sparklemotion::{css, html_document};

const THEME: &str = css!(":root { --accent: teal } a { color: var(--accent) }");

fn main() {
    let user = Some("Ada");
    let items = vec!["Lunch?", "Invoice"];
    let unread = items.len();
    let page = html_document! {
        <style>{THEME}</style>
        <style>"main { display: grid; gap: 8px } .badge:empty { display: none }"</style>
        <header>
            <img src="logo.png" alt="Logo">
            {if let Some(name) = user { <h1>"Hello, " {name}</h1> } else { <h1>"Hello"</h1> }}
        </header>
        <main data-unread={unread}>
            <span class="badge">{unread}</span>
            <ul>{for item in &items { <li>{*item}</li> }}</ul>
            {if unread == 0 { <p>"Nothing new"</p> } else {}}
            <br>
            <form on:submit={|_, _, _| {}}>
                <input name="q" required={unread > 0} disabled={false}>
                <button type="submit" on:click={|_, _, _| {}}>"Search"</button>
            </form>
        </main>
    };
    assert_eq!(page.nodes().len(), 4);
}
