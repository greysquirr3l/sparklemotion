//! The Pattern Lab handlers: the scripts of the lab's pages, re-created as typed Rust
//! handlers over the engine's own API.
//!
//! The pages are the real ones, copied into the conformance crate's fixtures. The tests drive
//! the handlers directly, so they check the behaviour the scripts had, not a rewrite of it.

use std::path::PathBuf;

use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div,
};
use sparklemotion::adapters::primary::document::HtmlDocument;
use sparklemotion::adapters::secondary::engine::{ResourceLoader, ResourceUrl};
use sparklemotion::domain::ids::NodeId;

#[path = "../examples/pattern_lab/fonts.rs"]
pub mod fonts;
#[path = "../examples/pattern_lab/handlers.rs"]
pub mod handlers;
#[path = "../examples/pattern_lab/navigation.rs"]
pub mod navigation;

/// Inside a test module so the test-only allowances cover the helpers too.
#[cfg(test)]
mod lab {
    use super::*;

    struct Shell {
        page: Entity<HtmlDocument>,
    }

    impl Render for Shell {
        fn render(&mut self, _: &mut Window, _: &mut Context<'_, Self>) -> impl IntoElement {
            div().size_full().child(self.page.clone())
        }
    }

    /// The directory the Pattern Lab pages live in.
    fn fixture_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../sparklemotion_conformance/fixtures/pattern_lab")
    }

    /// The page, as it is written.
    fn fixture(name: &str) -> String {
        let path = fixture_dir().join(name);
        std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("reading the page: {error}"))
    }

    /// A window showing the page, its first frame painted.
    fn open<'a>(
        cx: &'a mut TestAppContext,
        name: &str,
    ) -> (Entity<HtmlDocument>, &'a mut VisualTestContext) {
        let html = fixture(name);
        let (shell, vcx) = cx.add_window_view(move |_, cx| {
            let page = HtmlDocument::new(&html, "", cx).expect("parses");
            Shell {
                page: cx.new(|_| page),
            }
        });
        vcx.update(|window, _| window.activate_window());
        vcx.run_until_parked();
        let page = vcx.read(|cx| shell.read(cx).page.clone());
        (page, vcx)
    }

    /// The element the selector names.
    fn node(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, selector: &str) -> NodeId {
        vcx.read(|cx| {
            page.read(cx)
                .handle()
                .query_selector(cx, selector)
                .expect("parses")
                .unwrap_or_else(|| panic!("the page has {selector}"))
        })
    }

    /// Every element the selector names.
    fn nodes(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, selector: &str) -> Vec<NodeId> {
        vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.query_selector_all(selector))
                .expect("parses")
        })
    }

    /// The text the element holds.
    fn text(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, id: NodeId) -> String {
        vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.text_content(id))
                .expect("has text")
        })
    }

    /// Whether the element has the class.
    fn has_class(
        page: &Entity<HtmlDocument>,
        vcx: &VisualTestContext,
        id: NodeId,
        class: &str,
    ) -> bool {
        vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.has_class(id, class))
                .expect("has classes")
        })
    }

    /// The data attribute the element carries.
    fn data(page: &Entity<HtmlDocument>, vcx: &VisualTestContext, id: NodeId, key: &str) -> String {
        vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.data(id, key))
                .expect("has data")
                .unwrap_or_default()
        })
    }

    /// The popup toggle: the panel's hidden attribute comes and goes.
    #[test]
    fn the_popup_toggle_flips_the_hidden_attribute() {
        let mut cx = TestAppContext::single();
        let (page, vcx) = open(&mut cx, "2026_pattern_lab.html");
        let panel = node(&page, vcx, "#popup-panel");

        vcx.update(|_, cx| {
            let handle = page.read(cx).handle();
            let hidden = handle
                .update(cx, |engine| handlers::toggle_popup(engine, panel))
                .expect("toggles");
            assert!(hidden, "the panel is hidden after the first toggle");
            let hidden = handle
                .update(cx, |engine| handlers::toggle_popup(engine, panel))
                .expect("toggles");
            assert!(!hidden, "the panel is shown after the second toggle");
        });
    }

    /// The range slider's readout: the value the slider holds becomes the readout's text.
    #[test]
    fn the_range_readout_shows_the_sliders_value() {
        let mut cx = TestAppContext::single();
        let (page, vcx) = open(&mut cx, "2026_pattern_lab.html");
        let slider = node(&page, vcx, "#range-demo");
        let readout = node(&page, vcx, "#range-val");

        vcx.update(|_, cx| {
            let handle = page.read(cx).handle();
            handle
                .update(cx, |engine| {
                    handlers::show_range_value(engine, slider, readout)
                })
                .expect("shows the value");
        });

        assert_eq!(text(&page, vcx, readout), "50");
    }

    /// The colour picker's swatch: the colour becomes the swatch's background.
    #[test]
    fn the_colour_swatch_takes_the_pickers_colour() {
        let mut cx = TestAppContext::single();
        let (page, vcx) = open(&mut cx, "2026_pattern_lab.html");
        let picker = node(&page, vcx, "#color-pick");
        let swatch = node(&page, vcx, "#color-swatch");

        vcx.update(|_, cx| {
            let handle = page.read(cx).handle();
            handle
                .update(cx, |engine| handlers::show_colour(engine, picker, swatch))
                .expect("shows the colour");
        });

        let background = vcx.read(|cx| {
            page.read(cx)
                .handle()
                .read(cx, |doc| doc.computed_style(swatch, "background-color"))
                .expect("has a style")
        });
        assert!(
            background.contains("79, 70, 229"),
            "the swatch takes the picker's colour, got {background:?}"
        );
    }

    /// An element of the periodic table: its data fills the detail panel, and the panel opens.
    #[test]
    fn an_element_of_the_periodic_table_fills_the_detail_panel() {
        let mut cx = TestAppContext::single();
        let (page, vcx) = open(&mut cx, "periodic_table.html");
        let element = node(&page, vcx, ".el");
        let panel = node(&page, vcx, "#detail");

        vcx.update(|_, cx| {
            let handle = page.read(cx).handle();
            handle
                .update(cx, |engine| handlers::show_element(engine, element, panel))
                .expect("fills the panel");
        });

        assert_eq!(text(&page, vcx, node(&page, vcx, "#d-sym")), "H");
        assert_eq!(text(&page, vcx, node(&page, vcx, "#d-num")), "1");
        assert_eq!(text(&page, vcx, node(&page, vcx, "#d-name")), "Hydrogen");
        assert_eq!(
            text(&page, vcx, node(&page, vcx, "#d-cat")),
            "Reactive nonmetal"
        );
        assert!(
            has_class(&page, vcx, panel, "open"),
            "the panel is open after the element was clicked"
        );
    }

    /// The filter buttons: the one that was clicked becomes the active one, and every element
    /// outside the category is dimmed.
    #[test]
    fn a_filter_dimms_the_elements_outside_the_category() {
        let mut cx = TestAppContext::single();
        let (page, vcx) = open(&mut cx, "periodic_table.html");

        let buttons = nodes(&page, vcx, ".filter-btn");
        let elements = nodes(&page, vcx, ".el");
        let clicked = *buttons
            .iter()
            .find(|button| data(&page, vcx, **button, "cat") == "noble")
            .expect("a noble gas button");

        vcx.update(|_, cx| {
            let handle = page.read(cx).handle();
            handle
                .update(cx, |engine| {
                    handlers::filter(engine, &buttons, &elements, clicked, "noble")
                })
                .expect("filters");
        });

        assert!(
            has_class(&page, vcx, clicked, "active"),
            "the button that was clicked is the active one"
        );
        let hydrogen = node(&page, vcx, ".el");
        assert!(
            has_class(&page, vcx, hydrogen, "dimmed"),
            "an element outside the category is dimmed"
        );
        let helium = *elements
            .iter()
            .find(|element| data(&page, vcx, **element, "sym") == "He")
            .expect("helium");
        assert!(
            !has_class(&page, vcx, helium, "dimmed"),
            "an element in the category is not dimmed"
        );
    }

    /// Escape closes the detail panel, and no other key does.
    #[test]
    fn escape_closes_the_detail_panel() {
        let mut cx = TestAppContext::single();
        let (page, vcx) = open(&mut cx, "periodic_table.html");
        let element = node(&page, vcx, ".el");
        let panel = node(&page, vcx, "#detail");

        vcx.update(|_, cx| {
            let handle = page.read(cx).handle();
            handle
                .update(cx, |engine| handlers::show_element(engine, element, panel))
                .expect("fills the panel");
            let closed = handle
                .update(cx, |engine| {
                    handlers::close_on_escape(engine, panel, "escape")
                })
                .expect("closes");
            assert!(closed, "Escape closes the panel");
            let closed = handle
                .update(cx, |engine| handlers::close_on_escape(engine, panel, "a"))
                .expect("does not close");
            assert!(!closed, "another key does not close the panel");
        });

        assert!(
            !has_class(&page, vcx, panel, "open"),
            "the panel is closed after Escape"
        );
    }

    /// Only a page of the lab may be opened.
    #[test]
    fn a_link_outside_the_fixture_directory_is_refused() {
        let dir = fixture_dir();

        for href in [
            "https://example.com/page.html",
            "//example.com/page.html",
            "../Cargo.toml",
            "/etc/passwd",
            "not-a-page.html",
            "#a-fragment",
        ] {
            assert!(
                matches!(
                    navigation::resolve(&dir, href),
                    navigation::Target::Refused(_)
                ),
                "{href} is refused"
            );
        }

        assert!(
            matches!(
                navigation::resolve(&dir, "index.html"),
                navigation::Target::Page(_)
            ),
            "a page of the lab is allowed"
        );
    }
    /// The stagger replay: the list keeps its class, and the animation is told to start again.
    ///
    /// The engine's own test holds the animation back to the start, so this one checks that the
    /// handler leaves the list playing and does not fail.
    #[test]
    fn the_stagger_replay_leaves_the_list_playing() {
        let mut cx = TestAppContext::single();
        let (page, vcx) = open(&mut cx, "2026_pattern_lab.html");
        let list = node(&page, vcx, "#stagger-demo");

        vcx.update(|_, cx| {
            let handle = page.read(cx).handle();
            handlers::replay_stagger(&handle, list, cx).expect("replays");
        });

        assert!(
            has_class(&page, vcx, list, "playing"),
            "the list is still playing after the replay"
        );
    }

    /// The detail panel's close button closes the panel.
    #[test]
    fn the_close_button_closes_the_detail_panel() {
        let mut cx = TestAppContext::single();
        let (page, vcx) = open(&mut cx, "periodic_table.html");
        let element = node(&page, vcx, ".el");
        let panel = node(&page, vcx, "#detail");

        vcx.update(|_, cx| {
            let handle = page.read(cx).handle();
            handle
                .update(cx, |engine| handlers::show_element(engine, element, panel))
                .expect("fills the panel");
            handle
                .update(cx, |engine| handlers::close_panel(engine, panel))
                .expect("closes");
        });

        assert!(
            !has_class(&page, vcx, panel, "open"),
            "the panel is closed after the close button was clicked"
        );
    }

    /// The directory the example's own assets live in: this crate's `examples` directory.
    fn assets_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples")
    }

    /// The Google Fonts stylesheet is mapped to the repository's own Inter.
    #[test]
    fn the_google_fonts_url_is_mapped_to_the_local_inter() {
        let fonts = fonts::LabFonts::new(assets_dir());
        assert!(
            fonts.font().is_file(),
            "the Inter font is missing from crates/sparklemotion/examples/assets/; \
             it is tracked in git, so this checkout is incomplete"
        );

        let asked = ResourceUrl::parse(
            "https://fonts.googleapis.com/css2?family=Inter:wght@400;500;600;800&display=swap",
        )
        .expect("parses");
        let sheet = fonts.load(&asked, None).expect("serves the stylesheet");
        let sheet = String::from_utf8(sheet).expect("text");
        assert!(sheet.contains("@font-face"), "{sheet}");
        assert!(sheet.contains("'Inter'"), "{sheet}");
        assert!(sheet.contains("font-weight:400"), "{sheet}");
        assert!(sheet.contains("font-weight:800"), "{sheet}");

        let font =
            ResourceUrl::parse(&format!("file://{}", fonts.font().display())).expect("parses");
        let bytes = fonts.load(&font, None).expect("serves the font");
        assert!(bytes.len() > 100_000, "the font is the whole file");

        let other = ResourceUrl::parse("https://example.com/other.css").expect("parses");
        assert!(
            fonts.load(&other, None).is_err(),
            "the loader serves the font and nothing else"
        );
    }
    /// Every page of the lab parses, and its body is there.
    ///
    /// The pages are not painted here: the periodic table has a hundred and twenty clipped
    /// elements, and painting each page six times over costs more than the check is worth.
    #[test]
    fn every_page_of_the_lab_loads() {
        for name in [
            "index.html",
            "2026_pattern_lab.html",
            "2026_nth_letter_lab.html",
            "2026_scroll_timeline_lab.html",
            "periodic_table.html",
            "2026_html5_apis.html",
        ] {
            let cx = TestAppContext::single();
            let html = fixture(name);
            cx.update(|cx| {
                let page = HtmlDocument::new(&html, "", cx).expect("parses");
                assert!(
                    page.handle()
                        .query_selector(cx, "body")
                        .expect("parses")
                        .is_some(),
                    "{name} has a body"
                );
            });
        }
    }
}
