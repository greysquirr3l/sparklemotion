use sparklemotion::html;

fn main() {
    let _ = html! {
        <div>{if let Some(x) = Some(1) { {x} }}</div>
    };
}
