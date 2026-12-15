//! The states a recipe page can be rendered in.
//!
//! A recipe page is one of the CSS guides, copied as it stands. Its state says what the reader
//! has done to it: scrolled it, focused a field, typed in one, opened its menu. The same page is
//! then rendered in several states, and each state is compared with Chrome in the same state.
//!
//! A page declares its state in a meta tag, which is part of the page's wrapper and not part of
//! the guide: `<meta name="sparklemotion-recipe" content="scroll:.scroller=50">`
//!
//! The steps are separated by semicolons:
//!
//! - `scroll:<selector>=<pixels>` scrolls the container the selector names,
//! - `focus:<selector>` gives the element the selector names the focus,
//! - `type:<selector>=<text>` puts text in the field the selector names; the text is the
//!   rest of the step, so it may hold an `=`,
//! - `open:<selector>` opens the popover the selector names.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use gpui::{App, Entity};
use sparklemotion::adapters::primary::document::HtmlDocument;
use sparklemotion::adapters::secondary::engine::{EngineError, TextEdit};
use sparklemotion::domain::element_state::ElementState;
use sparklemotion::domain::geometry::{Point, Px};
use sparklemotion::domain::ids::NodeId;

/// The wait that lets Chrome's compositor finish a scroll, for the Chrome reference.
///
/// Chrome's compositor applies a programmatic scroll a frame after the script sets it, and a
/// scroll-driven animation samples the offset the compositor has rather than the one the
/// script asked for: the picture depends on which frame it is taken in, and the same page
/// comes out two different ways. The wait keeps the renderer busy until the frame that
/// carries the scroll has been produced, so the picture is of the settled page.
///
/// The wait is the renderer's own clock, so it costs the shot half a second.
const SETTLE: &str = "\
var until = Date.now() + 500; while (Date.now() < until) {}\n";

/// One thing the reader has done to the page.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// The scroll container the selector names is scrolled to this many CSS pixels.
    Scroll {
        /// The selector of the container.
        selector: String,
        /// How far down its content it is scrolled, in CSS pixels.
        offset: f32,
    },
    /// The element the selector names has the focus.
    Focus {
        /// The selector of the element.
        selector: String,
    },
    /// The text field the selector names holds this text.
    Type {
        /// The selector of the field.
        selector: String,
        /// The text the field holds.
        text: String,
    },
    /// The popover the selector names is open.
    Open {
        /// The selector of the popover.
        selector: String,
    },
}

/// The steps a page is put through before its frame is taken.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    /// The steps, in the order they are applied.
    pub steps: Vec<Step>,
}

impl State {
    /// Reads the state from the content of a `<meta name="sparklemotion-recipe">` tag. An empty
    /// content is a page in its resting state.
    ///
    /// # Errors
    ///
    /// Returns an error for a step that names no action, or one whose value does not read as
    /// it should.
    pub fn parse(content: &str) -> Result<Self> {
        let mut steps = Vec::new();
        for step in content.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            let (action, rest) = step
                .split_once(':')
                .with_context(|| format!("recipe step {step:?} names no action"))?;
            // The value is what is left of the step, so a typed text may hold an '='.
            let (selector, value) = match rest.split_once('=') {
                Some((selector, value)) => (selector.trim(), Some(value)),
                None => (rest.trim(), None),
            };
            steps.push(match action.trim() {
                "scroll" => {
                    let value = value.context("a scroll step needs a pixel count")?;
                    let offset = value
                        .trim()
                        .parse::<f32>()
                        .with_context(|| format!("scroll step {step:?} has no pixel count"))?;
                    Step::Scroll {
                        selector: selector.to_owned(),
                        offset,
                    }
                }
                "focus" => Step::Focus {
                    selector: selector.to_owned(),
                },
                "type" => Step::Type {
                    selector: selector.to_owned(),
                    text: value.unwrap_or_default().to_owned(),
                },
                "open" => Step::Open {
                    selector: selector.to_owned(),
                },
                other => bail!("recipe step {other:?} names no action Sparklemotion knows"),
            });
        }
        Ok(Self { steps })
    }

    /// The JavaScript that puts a page into this state, for the Chrome reference.
    ///
    /// Every step runs when the page has loaded: the elements they name exist by then, and the
    /// layout they are measured against is the final one.
    ///
    /// A scroll is made instant before it is set. Chrome's compositor animates a programmatic
    /// scroll towards the offset the script sets, and a scroll-driven animation samples the
    /// offset the compositor has, not the one the script asked for: a scroll that is animated
    /// lands a little short of where it was set, and how short depends on which frame the
    /// picture is taken in, so the same page comes out two different ways. With the behaviour
    /// set to `auto` the scroll is where it was put.
    ///
    /// The scroll is set once the page has loaded rather than while it is still parsing. A
    /// scroll set while the page parses is clamped by the scroll range the container has at
    /// that moment, which is not the range it has when the picture is taken, so the page is
    /// not scrolled as far as it was asked to be. Set after the load, the range is the final
    /// one and the offset is the one asked for.
    ///
    /// A page that is scrolled waits for the scroll to settle before the picture is taken
    /// (see [`SETTLE`]). Chrome's compositor carries the scroll to the scroll-driven
    /// animation a frame after the script sets it, so without the wait the picture is of
    /// whichever frame the shot landed in, and the app bar's height in it is a fraction of a
    /// pixel off the height it has when the scroll has settled.
    #[must_use]
    pub fn script(&self) -> String {
        let mut body = String::new();
        let mut scrolled = false;
        // Writing to a String cannot fail, so the result of each write is ignored.
        for step in &self.steps {
            match step {
                Step::Scroll { selector, offset } => {
                    scrolled = true;
                    let _ignored = write!(
                        body,
                        "var el = document.querySelector({});\n\
                         if (el) {{ el.getBoundingClientRect(); el.style.scrollBehavior = 'auto'; \
                         el.scrollTop = {}; }}\n",
                        quote(selector),
                        offset
                    );
                }
                Step::Focus { selector } => {
                    let _ignored = write!(
                        body,
                        "var el = document.querySelector({});\nif (el) el.focus();\n",
                        quote(selector)
                    );
                }
                Step::Type { selector, text } => {
                    let _ignored = write!(
                        body,
                        "var el = document.querySelector({});\n\
                         if (el) {{ el.value = {}; el.dispatchEvent(new Event('input')); }}\n",
                        quote(selector),
                        quote(text)
                    );
                }
                Step::Open { selector } => {
                    let _ignored = write!(
                        body,
                        "var el = document.querySelector({});\n\
                         if (el && el.showPopover) el.showPopover();\n",
                        quote(selector)
                    );
                }
            }
        }
        if scrolled {
            body.push_str(SETTLE);
        }
        format!(
            "(function () {{\n\
             function run() {{\n{body}\n}}\n\
             if (document.readyState === 'complete') {{ run(); }}\n\
             else {{ window.addEventListener('load', run); }}\n\
             }})();\n"
        )
    }
}

/// A JavaScript string literal for `text`.
fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The page with the script that puts it into the state added, for the Chrome reference.
///
/// The script goes at the end of the body, so the elements it names exist when it runs. A page
/// without a body gets the script appended.
///
/// # Examples
///
/// ```
/// use sparklemotion_conformance::recipe::{State, with_script};
///
/// let html = "<body><p>hi</p></body>";
/// let out = with_script(html, &State::default());
/// assert!(out.starts_with("<body>"));
/// assert!(out.contains("addEventListener('load'"));
/// ```
#[must_use]
pub fn with_script(html: &str, state: &State) -> String {
    let script = format!("<script>\n{}</script>\n", state.script());
    html.rfind("</body>").map_or_else(
        || {
            let mut out = html.to_owned();
            out.push_str(&script);
            out
        },
        |at| {
            let mut out = String::with_capacity(html.len() + script.len());
            out.push_str(&html[..at]);
            out.push_str(&script);
            out.push_str(&html[at..]);
            out
        },
    )
}

/// The page with the script that puts it into `state`, written next to `page`.
///
/// The copy sits next to the page so the relative links in it still resolve, and is named so
/// the fixture discovery does not pick it up. The caller removes it when it is done with it.
///
/// # Errors
///
/// Returns an error when the page cannot be read or the copy cannot be written.
pub fn staged_page(page: &Path, state: &State) -> Result<PathBuf> {
    let html = fs::read_to_string(page).with_context(|| format!("reading {}", page.display()))?;
    let staged = page.with_extension("chrome.htm");
    fs::write(&staged, with_script(&html, state))
        .with_context(|| format!("writing {}", staged.display()))?;
    Ok(staged)
}

/// Puts a page into the state, as the reader would have.
///
/// # Errors
///
/// Returns an error when a step names something the page does not have, or when the engine
/// refuses the edit.
pub fn apply(page: &Entity<HtmlDocument>, state: &State, cx: &mut App) -> Result<()> {
    for step in &state.steps {
        match step {
            Step::Scroll { selector, offset } => {
                let node = find(page, selector, cx)?;
                page.update(&mut *cx, |page, cx| {
                    page.scroll_to(node, Point::new(Px(0.0), Px(*offset)), cx);
                });
            }
            Step::Focus { selector } => {
                let node = find(page, selector, cx)?;
                page.update(&mut *cx, |page, cx| {
                    let handle = page.handle();
                    handle.update(cx, |doc| doc.set_state(node, ElementState::Focus, true))
                })?;
            }
            Step::Type { selector, text } => {
                let node = find(page, selector, cx)?;
                page.update(&mut *cx, |page, cx| {
                    let handle = page.handle();
                    handle.update(cx, |doc| {
                        doc.edit_text(node, TextEdit::Insert(text.clone()))?;
                        Ok::<(), EngineError>(())
                    })
                })?;
            }
            Step::Open { selector } => {
                let node = find(page, selector, cx)?;
                page.update(&mut *cx, |page, cx| page.show_popover(node, cx))?;
            }
        }
    }
    Ok(())
}

/// The first element that matches `selector`.
fn find(page: &Entity<HtmlDocument>, selector: &str, cx: &App) -> Result<NodeId> {
    page.read(cx)
        .handle()
        .query_selector(cx, selector)
        .with_context(|| format!("recipe selector {selector:?} does not parse"))?
        .with_context(|| format!("recipe selector {selector:?} matches nothing"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_reads_the_steps_of_its_meta_tag() {
        let state =
            State::parse("scroll:.scroller=50;focus:#username;type:#a=b=c;open:#m").expect("reads");
        assert_eq!(
            state.steps,
            vec![
                Step::Scroll {
                    selector: ".scroller".to_owned(),
                    offset: 50.0
                },
                Step::Focus {
                    selector: "#username".to_owned()
                },
                Step::Type {
                    selector: "#a".to_owned(),
                    text: "b=c".to_owned()
                },
                Step::Open {
                    selector: "#m".to_owned()
                },
            ]
        );
    }

    #[test]
    fn an_empty_state_is_a_page_at_rest() {
        assert_eq!(State::parse("").expect("reads").steps, Vec::new());
        assert_eq!(State::default().steps, Vec::new());
    }

    #[test]
    fn a_step_that_reads_wrongly_is_refused() {
        assert!(State::parse("scroll:.scroller").is_err());
        assert!(State::parse("scroll:.scroller=far").is_err());
        assert!(State::parse("wobble:#a").is_err());
        assert!(State::parse("noaction").is_err());
    }

    #[test]
    fn the_script_puts_the_page_into_the_same_state() {
        let state =
            State::parse("scroll:.scroller=50;focus:#username;type:#a=x;open:#m").expect("reads");
        let script = state.script();
        assert!(script.contains("el.scrollTop = 50"), "{script}");
        assert!(script.contains("el.focus()"), "{script}");
        assert!(script.contains(r#"el.value = "x""#), "{script}");
        assert!(script.contains("el.showPopover()"), "{script}");
        assert!(script.contains("addEventListener('load'"), "{script}");
    }

    #[test]
    fn the_scroll_is_made_instant_and_waited_for() {
        let state = State::parse("scroll:.scroller=50").expect("reads");
        let script = state.script();
        assert!(
            script.contains("el.style.scrollBehavior = 'auto'"),
            "the scroll is not animated: {script}"
        );
        assert!(
            script.contains("addEventListener('load', run)"),
            "the page is waited for: {script}"
        );
        // The scroll is set by the function the load event calls, and by nothing else: the
        // layout is final by then, so the offset is the one the page asked for.
        let run = script
            .split_once("function run() {")
            .expect("the run function")
            .1;
        let body = run
            .split_once("\n}")
            .expect("the body of the run function")
            .0;
        assert!(
            body.contains("el.scrollTop = 50"),
            "the scroll is set when the page has loaded: {script}"
        );
    }

    #[test]
    fn a_scrolled_page_waits_for_the_scroll_to_settle() {
        let scrolled = State::parse("scroll:.scroller=50").expect("reads").script();
        assert!(
            scrolled.contains("Date.now()"),
            "the scroll is given time to settle: {scrolled}"
        );
        // The wait is the last thing the script does, so it is after every step.
        let at = scrolled.find("Date.now()").expect("the wait");
        let scroll = scrolled.find("el.scrollTop = 50").expect("the scroll");
        assert!(scroll < at, "the wait comes after the scroll: {scrolled}");
        // A page that is not scrolled has no scroll to wait for.
        let at_rest = State::parse("focus:#username").expect("reads").script();
        assert!(
            !at_rest.contains("Date.now()"),
            "a page that is not scrolled does not wait: {at_rest}"
        );
    }

    #[test]
    fn a_quote_keeps_the_javascript_a_string() {
        assert_eq!(quote("a\"b"), r#""a\"b""#);
        assert_eq!(quote("a\\b"), r#""a\\b""#);
    }
}
