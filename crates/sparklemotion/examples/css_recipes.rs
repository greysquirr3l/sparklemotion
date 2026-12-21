//! The three CSS guides in one window, as tabs.
//!
//! Each tab is a document: the guide's own HTML and CSS, with the theme the three share in
//! front of it. The tabs are native GPUI elements; the pages are HTML the engine lays out and
//! GPUI paints.
//!
//! ```text
//! cargo run -p sparklemotion --example css_recipes --features document
//! ```

use std::cell::RefCell;
use std::fmt;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, Entity, MouseButton, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, rgb, size,
};
use sparklemotion::adapters::primary::document::HtmlDocument;

/// The theme the three recipes share.
/// The window's application identifier: on Wayland the compositor's "class",
/// which is what its window rules match on.
const APP_ID: &str = "io.github.greysquirr3l.sparklemotion.css-recipes";
/// The window's title: the toplevel title the compositor shows and matches on.
const WINDOW_TITLE: &str = "Sparklemotion - CSS Recipes";

const THEME: &str = "\n/* The theme the three recipes share. */\n:root { --brand: #415f91; --surface: #f0f2f8; --tint: #e9eef6; --ink: #1a1c20; }\nhtml, body {\n  margin: 0;\n  font: 15px/1.5 -apple-system, 'Helvetica Neue', sans-serif;\n  color: var(--ink);\n  background: #ffffff;\n}\n";

/// The collapsing header, from the guide.
const HEADER_HTML: &str = "<div class=\"scroller\">\n  <header class=\"appbar\">\n    <h1>Messages</h1>\n  </header>\n\n  <main class=\"content\">\n    <p>Scroll down to watch the app bar smoothly collapse...</p>\n    <p>The app bar is 152 pixels tall at the top of the scroll, and 64 pixels once the first 100 pixels have gone by.</p>\n    <p>Its title shrinks from 32 pixels to 22 pixels over the same distance.</p>\n    <p>Its surface changes from white to the Material 3 container tint, #e9eef6.</p>\n    <p>Every one of those changes is a scroll-driven animation, so there is no scroll listener anywhere.</p>\n    <p>The timeline is named --page on the scroller, and the bar reads it with animation-timeline.</p>\n    <p>The range is 0 to 100 pixels, so the collapse is over the first hundred pixels of scroll.</p>\n    <p>The easing is linear, so the bar tracks the finger one to one.</p>\n    <p>Past a hundred pixels the bar stays collapsed, because the fill mode is both.</p>\n    <p>The title sits at the bottom of the bar, because the bar is a grid with align-content: end.</p>\n    <p>A reader who prefers less motion gets the compact bar instead, because the enhancement sits inside a prefers-reduced-motion query.</p>\n    <p>The scroll container is the full height of the viewport, so the page itself does not scroll.</p>\n    <p>The scroll padding is eighty pixels, so an anchored link is not hidden behind the sticky bar.</p>\n    <p>The bar sits above the content with a z-index of ten, and its background is opaque.</p>\n    <p>The header and the heading are real elements, so a screen reader knows what they are.</p>\n    <p>Nothing here needs JavaScript, which is the point of the pattern.</p>\n    <p>The content below the bar is long enough to scroll through, so every state of the bar can be reached.</p>\n    <p>A scroll of fifty pixels leaves the bar halfway between its tall and its short form.</p>\n    <p>A scroll of a hundred pixels has the bar fully collapsed, and the rest of the scroll changes nothing.</p>\n    <p>The bar stays collapsed for as long as the page is scrolled, because the animation fills forwards.</p>\n    <p>The colour of the bar at fifty pixels is halfway between white and the container tint.</p>\n    <p>The title at fifty pixels is halfway between 32 and 22 pixels, so it is 27 pixels tall.</p>\n    <p>Everything the bar does is a function of the scroll offset alone, and the offset alone.</p>\n    <p>The browser does the same work with the same two declarations, a named timeline and a range.</p>\n    <p>That is the whole pattern: a named scroll timeline, a range in pixels, and a keyframe.</p>\n    <p>The keyframe only says what the short form looks like, with a to and nothing else.</p>\n    <p>The animation is linear, so there is no easing to argue about.</p>\n    <p>The fill mode is both, so the bar is in its long form before the scroll starts.</p>\n    <p>The bar is sticky, so it stays at the top of the scroller while the content goes under it.</p>\n    <p>The content is longer than the viewport, so the scroller really scrolls.</p>\n    <p>And the scroll padding keeps an anchored link clear of the bar.</p>\n    <p>That is all of it.</p>\n  </main>\n</div>";
const HEADER_CSS: &str = "\n/* Scroll container that drives the animation timeline */\n.scroller {\n  height: 100dvh; /* Required so the container actually overflows and scrolls */\n  overflow-y: auto;\n  scroll-timeline-name: --page;\n  background: #ffffff;\n}\n\n/* Large M3 top app bar that collapses on scroll */\n.appbar {\n  position: sticky;\n  top: 0;\n  z-index: 10;\n  box-sizing: border-box;\n  height: 152px;\n  display: grid;\n  align-content: end;\n  padding: 16px;\n  font-size: 32px;\n  background: #ffffff;\n\n  /* Link the keyframe animation directly to scroll progress */\n  animation: collapse linear both;\n  animation-timeline: --page;\n  animation-range: 0 100px;\n}\n\n.appbar h1 {\n  margin: 0;\n  font-size: inherit; /* Inherits the animated font-size from .appbar */\n  font-weight: 500;\n  line-height: 1.2;\n}\n\n.content {\n  padding: 16px;\n}\n\n/* Compact scrolled state (Material 3 surface container tint) */\n@keyframes collapse {\n  to {\n    height: 64px;\n    font-size: 22px;\n    background: #e9eef6;\n  }\n}\n\n/* From the guide's accessibility checklist. */\n.scroller { scroll-padding-top: 80px; }\n";

/// The floating label, from the guide.
const FIELD_HTML: &str = "<div class=\"field\">\n  <label for=\"username\">Username</label>\n  <input id=\"username\" type=\"text\" placeholder=\" \" />\n</div>";
const FIELD_CSS: &str = "\n/* Container: filled background, rounded top corners, subtle bottom line */\n.field {\n  position: relative;\n  background: #e2e2e9;\n  border-radius: 4px 4px 0 0;\n  box-shadow: inset 0 -1px 0 #44474e;\n}\n\n/* Base input reset to pair with the floating label */\n.field input {\n  width: 100%;\n  box-sizing: border-box;\n  border: none;\n  outline: none;\n  background: transparent;\n  padding: 24px 16px 8px; /* Top padding makes room for the floated label */\n  font-size: 16px;        /* Prevents iOS Safari auto-zoom on focus */\n}\n\n/* Floating label default state */\n.field label {\n  position: absolute;\n  left: 16px;\n  top: 18px;\n  color: #44474e;\n  font-size: 16px;\n  pointer-events: none;\n  transition: translate 0.2s, font-size 0.2s, color 0.2s;\n}\n\n/* Float label up when focused OR when the input contains text */\n.field:focus-within label,\n.field:has(input:not(:placeholder-shown)) label {\n  translate: 0 -10px;\n  font-size: 12px;\n}\n\n/* Highlight label color only while actively focused */\n.field:focus-within label {\n  color: #415f91;\n}\n\n/* Animated focus underline (starts hidden at 0 width in the center) */\n.field::after {\n  content: \"\";\n  position: absolute;\n  inset: auto 0 0;\n  height: 2px;\n  background: #415f91;\n  scale: 0 1;\n  transform-origin: center;\n  transition: scale 0.25s;\n}\n\n/* Expand underline to full width on focus */\n.field:focus-within::after {\n  scale: 1;\n}\n\n/* Match the blinking text cursor to your brand color */\ninput {\n  caret-color: #415f91;\n}\n\n/* Show focus ring primarily for keyboard navigation */\ninput:focus-visible {\n  outline: 2px solid #415f91;\n  outline-offset: 2px;\n}\n";

/// The split button, from the guide.
const SPLIT_HTML: &str = "<div class=\"split\">\n  <button type=\"button\">Save</button>\n  <button type=\"button\" popovertarget=\"m\" class=\"chev\" aria-label=\"More save options\">&#8604;</button>\n</div>\n\n<div id=\"m\" popover class=\"menu\">\n  <button type=\"button\">Save as draft</button>\n  <button type=\"button\">Save &amp; publish</button>\n  <button type=\"button\">Export copy</button>\n</div>\n\n<p>\n  <button type=\"button\" class=\"btn\">Filled</button>\n  <button type=\"button\" class=\"btn btn--tonal\">Tonal</button>\n  <button type=\"button\" class=\"btn btn--outlined\">Outlined</button>\n</p>";
const SPLIT_CSS: &str = "\n/* Anchor container for the split button */\n.split {\n  display: inline-flex;\n  gap: 2px;\n  anchor-name: --split;\n}\n\n/* Shared Material 3 button base */\n.split button {\n  border: none;\n  background: #415f91;\n  color: #ffffff;\n  font-size: 14px;\n  font-weight: 500;\n  height: 40px;\n  padding: 0 20px;\n  cursor: pointer;\n  transition: background-color 0.2s, border-radius 0.2s;\n}\n\n/* M3 asymmetric inner/outer radii for split buttons */\n.split button:first-child {\n  border-radius: 20px 4px 4px 20px;\n}\n\n.split .chev {\n  padding: 0 14px;\n  border-radius: 4px 20px 20px 4px;\n  transition: rotate 0.2s ease, background-color 0.2s;\n}\n\n.split button:hover {\n  background: color-mix(in srgb, #415f91, white 8%);\n}\n\n/* Anchored dropdown menu */\n.menu {\n  inset: auto;\n  position-anchor: --split;\n  top: anchor(bottom);\n  left: anchor(left);\n  margin: 4px 0 0;\n  border-radius: 4px 4px 20px 20px;\n\n  /* Visual styling for the menu surface */\n  border: none;\n  padding: 6px;\n  min-width: anchor-size(width);\n  background: #f0f2f8;\n  box-shadow: 0 4px 12px rgb(0 0 0 / 0.14);\n}\n\n.menu button {\n  display: block;\n  width: 100%;\n  text-align: left;\n  border: none;\n  background: transparent;\n  padding: 10px 14px;\n  border-radius: 12px;\n  font-size: 14px;\n  color: #1a1c20;\n  cursor: pointer;\n}\n\n.menu button:hover {\n  background: rgb(65 95 145 / 0.1);\n}\n\n/* Rotate chevron smoothly whenever the adjacent popover is open */\n.split:has(+ :popover-open) .chev {\n  rotate: 180deg;\n}\n\n/* Smooth entry and exit animations for popovers */\n.menu {\n  opacity: 0;\n  translate: 0 -6px;\n  transition:\n    opacity 0.2s ease,\n    translate 0.2s ease,\n    overlay 0.2s allow-discrete,\n    display 0.2s allow-discrete;\n}\n\n.menu:popover-open {\n  opacity: 1;\n  translate: 0 0;\n\n  @starting-style {\n    opacity: 0;\n    translate: 0 -6px;\n  }\n}\n\n/* Material 3 button variants with color-mix() */\n.btn {\n  --btn-bg: #415f91;\n  --btn-fg: #ffffff;\n\n  display: inline-flex;\n  align-items: center;\n  justify-content: center;\n  gap: 8px;\n  height: 40px;\n  padding: 0 24px;\n  border-radius: 999px;\n  border: none;\n  font-size: 14px;\n  font-weight: 500;\n  cursor: pointer;\n  background: var(--btn-bg);\n  color: var(--btn-fg);\n  transition: background-color 0.15s ease, box-shadow 0.15s ease;\n}\n\n/* Hover and active state layers */\n.btn:hover {\n  background: color-mix(in srgb, var(--btn-bg), var(--btn-fg) 8%);\n}\n\n.btn:active {\n  background: color-mix(in srgb, var(--btn-bg), var(--btn-fg) 12%);\n}\n\n/* Tonal variant */\n.btn--tonal {\n  --btn-bg: #d6e3ff;\n  --btn-fg: #132c52;\n}\n\n/* Outlined variant */\n.btn--outlined {\n  --btn-bg: transparent;\n  --btn-fg: #415f91;\n  box-shadow: inset 0 0 0 1px #74777f;\n}\n";

/// The tabs, in the order they are shown.
const TABS: [&str; 3] = ["Collapsing header", "Floating label", "Split button"];

struct Shell {
    recipes: Vec<Entity<HtmlDocument>>,
    selected: usize,
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let tabs =
            div()
                .flex()
                .gap_2()
                .p_2()
                .bg(rgb(0x00f6_f2f8))
                .children(TABS.iter().enumerate().map(|(index, name)| {
                    let selected = index == self.selected;
                    div()
                        .px_3()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .bg(if selected {
                            rgb(0x0041_5f91)
                        } else {
                            rgb(0x00e2_e2e9)
                        })
                        .text_color(if selected {
                            rgb(0x00ff_ffff)
                        } else {
                            rgb(0x001a_1c20)
                        })
                        .child(*name)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.selected = index;
                                cx.notify();
                            }),
                        )
                }));
        // The pages are all there or the window never opens, so the list is never empty
        // in practice; the empty state is here so the render cannot panic if it ever is.
        let page = self
            .recipes
            .get(self.selected)
            .or_else(|| self.recipes.first())
            .cloned();
        // A flex child that holds a document needs `min_h_0` (and `min_w_0`), or a tall
        // document grows the row instead of being clipped to it.
        let content = page.map_or_else(
            || {
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child("No recipe loaded.")
            },
            |page| div().flex_1().min_w_0().min_h_0().child(page),
        );
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(tabs)
            .child(content)
    }
}

#[derive(Debug)]
struct Failed(String);

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Failed {}

fn open(cx: &mut App) -> Result<(), Failed> {
    let recipes: Vec<(&str, &str)> = vec![
        (HEADER_HTML, HEADER_CSS),
        (FIELD_HTML, FIELD_CSS),
        (SPLIT_HTML, SPLIT_CSS),
    ];
    let pages = recipes
        .into_iter()
        .map(|(html, css)| {
            HtmlDocument::new(html, &format!("{THEME}\n{css}"), cx)
                .map_err(|error| Failed(format!("a recipe did not load: {error}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let bounds = Bounds::centered(None, size(px(900.0), px(620.0)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some(APP_ID.to_string()),
            ..Default::default()
        },
        |window, cx| {
            window.set_window_title(WINDOW_TITLE);
            let recipes = pages
                .into_iter()
                .map(|page| cx.new(|_| page))
                .collect::<Vec<_>>();
            cx.new(|_| Shell {
                recipes,
                selected: 0,
            })
        },
    )
    .map(drop)
    .map_err(|error| Failed(format!("could not open a window: {error}")))
}

fn main() -> Result<(), Failed> {
    // Say which build this is: cargo skips an example whose required features
    // are off and leaves the previous binary in place, so a stale program can
    // answer for the current source.
    eprintln!("[build] sparklemotion {}", env!("SPARKLEMOTION_BUILD"));

    let failure: Rc<RefCell<Option<Failed>>> = Rc::new(RefCell::new(None));
    gpui_platform::application().run({
        let failure = Rc::clone(&failure);
        move |cx: &mut App| {
            if let Err(error) = open(cx) {
                *failure.borrow_mut() = Some(error);
                return;
            }
            cx.activate(true);
        }
    });
    failure.borrow_mut().take().map_or(Ok(()), Err)
}
