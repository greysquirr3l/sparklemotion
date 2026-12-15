//! The document view on GPUI's test platform, which every OS has. The pixel tests are in
//! `tests.rs`, on macOS.

use gpui::TestAppContext;

use super::{DocumentEvent, HtmlDocument, Sizing};

#[test]
fn a_window_presents_once_until_the_document_changes() {
    let mut cx = TestAppContext::single();
    let window = cx.add_window(|_, cx| {
        HtmlDocument::new("<p id=p>hi</p>", "p{color:red}", cx)
            .expect("parses")
            .sizing(Sizing::Fill)
    });
    let page = window.root(&mut cx).expect("the root view");
    let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = std::rc::Rc::clone(&events);
    cx.update(|cx| {
        cx.subscribe(&page, move |_, event: &DocumentEvent, _| {
            seen.borrow_mut().push(event.clone());
        })
        .detach();
    });
    let draw = |cx: &mut TestAppContext| {
        window
            .update(cx, |_, window, _| window.refresh())
            .expect("window alive");
        cx.run_until_parked();
        cx.update(|cx| page.read(cx).stats(cx))
    };
    let first = draw(&mut cx);
    assert_eq!(first.present.resolves, 1);
    assert_eq!(draw(&mut cx).present.resolves, 1, "an idle frame");

    let handle = cx.update(|cx| page.read(cx).handle());
    let p = cx
        .update(|cx| handle.query_selector(cx, "#p"))
        .expect("parses")
        .expect("found");
    let text = cx.update(|cx| handle.read(cx, |doc| doc.text_content(p)));
    assert_eq!(text.as_deref(), Ok("hi"));
    cx.update(|cx| handle.update(cx, |doc| doc.set_text(p, "bye")))
        .expect("edits");
    assert_eq!(draw(&mut cx).present.resolves, 2);

    page.update(&mut cx, |page, cx| page.add_stylesheet("p{color:blue}", cx))
        .expect("adds");
    page.update(&mut cx, |page, cx| page.set_html("<p>again</p>", cx))
        .expect("replaces");
    assert!(
        page.update(&mut cx, |page, cx| page.set_variable("color", "red", cx))
            .is_err()
    );
    let settled = draw(&mut cx).present;
    assert!(settled.resolves >= 3, "{settled:?}");
    assert_eq!(
        draw(&mut cx).present.resolves,
        settled.resolves,
        "idle again"
    );
    let presented = events
        .borrow()
        .iter()
        .filter(|e| matches!(e, DocumentEvent::Presented { revision: _ }))
        .count();
    // The window drew its first frame when it opened, before the subscription.
    assert_eq!(u64::try_from(presented + 1), Ok(settled.builds));
    assert!(format!("{:?}", page.read_with(&cx, |page, _| format!("{page:?}"))).contains("Fill"));
}
