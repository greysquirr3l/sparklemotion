# The Pattern Lab in Sparklemotion

The six pages of the Pattern Lab, copied from the private `pattern_lab` repository into
`crates/sparklemotion_conformance/fixtures/pattern_lab/` as they are written, and their scripts
re-created as typed Rust handlers in `crates/sparklemotion/examples/pattern_lab/`.

This is the honest report: what works, what does not, and what has not been done yet.

## What is here

The pages are byte for byte the files in `https://github.com/greysquirr3l/pattern_lab`. Nothing
in them is rewritten to fit the engine. The one difference between a page and its copy is the
font: the pages ask Google Fonts for Inter, and the resource loader answers that one URL with
the repository's own copy. The HTML is untouched.

The scripts are not run. Each one is re-created as a typed Rust handler over the engine's own
API, and the page's own CSS does the rest: the lab styles `.el.dimmed`,
`.detail-panel.open` and `.filter-btn.active`, so a handler only moves classes around and
fills in text.

| Page | The script | The Rust handler |
| --- | --- | --- |
| `2026_pattern_lab.html` | the stagger replay button | `handlers::replay_stagger` |
| `2026_pattern_lab.html` | the popup toggle | `handlers::toggle_popup` |
| `2026_pattern_lab.html` | the range readout | `handlers::show_range_value` |
| `2026_pattern_lab.html` | the colour swatch | `handlers::show_colour` |
| `periodic_table.html` | the element that fills the detail panel | `handlers::show_element` |
| `periodic_table.html` | the filter buttons | `handlers::filter` |
| `periodic_table.html` | the close button and Escape | `handlers::close_panel`, `handlers::close_on_escape` |

## Navigation

The document never follows a link itself. A click on a link emits a typed event,
`DomEventKind::Navigate { href }`, and the example decides what to do with it.

Only a file inside the fixture directory may be opened. Everything else is refused: a link to
another host, a protocol-relative URL, a link that climbs out of the directory with `..`, an
absolute path, a link to something that is not a file, and a fragment on its own. The refusal
is in `navigation::resolve`, and `crates/sparklemotion/tests/pattern_lab.rs` holds it.

## The font

The pages ask Google Fonts for Inter, and Sparklemotion makes no network requests. The engine now
lets a loader answer a network URL, so the example's loader maps that one URL to a local
`@font-face` stylesheet and serves `crates/sparklemotion/examples/assets/Inter-Regular.ttf`.

The font file is tracked in git, with the SIL OFL licence beside it: the repository ships
the font it tests against, so a fresh clone runs the tests with no setup step. A test that
needs the font fails with a message naming the path rather than passing silently.

What this does not match Chrome: Chrome asks Google Fonts for four weights of Inter, and the
repository keeps one static file, so every weight is the same face and the browser picks it
the way it would pick a static one. The bold weights are therefore not Inter's own bold.

## What is verified

`crates/sparklemotion/tests/pattern_lab.rs` holds eleven tests, and they run against the real pages:

- every page of the lab parses, and its body is there;
- the popup toggle flips the panel's `hidden` attribute;
- the range readout shows the slider's value;
- the colour swatch takes the picker's colour;
- the stagger replay leaves the list playing;
- an element of the periodic table fills the detail panel, and the panel opens;
- a filter dims the elements outside the category, and leaves the ones inside it alone;
- the close button and Escape close the panel, and no other key does;
- a link outside the fixture directory is refused;
- the Google Fonts URL is mapped to the local Inter.

The engine's own test holds that a loader may serve a network URL, and the one beside it
holds that a loader that does not serve the scheme leaves the network disabled.

## What is not done yet

- **The thirteen demos in `2026_html5_apis.html`.** The page carries 24 KB of JavaScript for
  Local Storage, Geolocation, Drag and Drop, Web Workers, Intersection Observer, Clipboard,
  Fullscreen, History, Web Speech, Notification, Page Visibility, BroadcastChannel and
  Popover. None of them is re-created yet. The page loads; its script does nothing.
- **The Chrome reftests.** There are no reference images for these pages yet, so nothing is
  compared with Chrome. The pages are checked by behaviour, not by pixels.
- **The macOS services.** CoreLocation geolocation, macOS user notifications and the speech
  synthesizer need a signed `.app` bundle with the right usage descriptions, and an
  unsigned `cargo run` binary may be refused. They can only be verified by hand, and they
  have not been.
- **The filter button's own background.** The page's script recolours the button with the
  category's colour. The Rust handler leaves that to the page's CSS, which gives the active
  button a colour but not the category's. The category colour still shows on the button's
  dot, and the row of buttons still reads.
- **The stagger replay's restart.** The handler removes the class, flushes the styles and
  adds the class back. The engine's own test holds that this puts the animation back to the
  start; the example's test holds that the list keeps its class.

## Before this repository goes public

The Pattern Lab's own repository is private, and so is this one, so the copies are published
nowhere yet. The owner of the Pattern Lab must confirm that these fixtures may be published
before `sparklemotion` goes public. The question is open until they do.
