use sparklemotion::html;

fn main() {
    let _ = html! {
        <div on_click(|_, _, _| {}) id={"a"} />
    };
}
