//! Paint backend tests that need a window.
//!
//! They run GPUI's `HeadlessAppContext` with the real CoreText text system and the headless
//! Metal renderer, so they check real pixels. Both exist on macOS only; the other platforms
//! compile the backend and run the unit tests next to each module.

#[cfg(target_os = "macos")]
mod harness;
#[cfg(target_os = "macos")]
mod pixels;
#[cfg(target_os = "macos")]
mod raster_cache;
#[cfg(all(target_os = "macos", feature = "document"))]
mod text;

/// Builds the element on every platform, so the type is used where the window tests above
/// are not compiled.
#[test]
fn a_display_list_element_holds_the_painter_it_is_given() {
    use std::{cell::RefCell, rc::Rc, sync::Arc};

    use super::{DisplayListElement, Painter};
    use crate::domain::display_list::DisplayList;
    use crate::domain::resources::ResourceTable;

    let painter = Rc::new(RefCell::new(Painter::new()));
    let element = DisplayListElement::new(
        Arc::new(DisplayList::default()),
        Arc::new(ResourceTable::new()),
        Rc::clone(&painter),
    );
    assert_eq!(Rc::strong_count(&painter), 2);
    drop(element);
    assert_eq!(Rc::strong_count(&painter), 1);
}
