use sparklemotion::html;

fn main() {
    let _ = html! {
        <img source={"a.png"} source={"b.png"} />
    };
}
