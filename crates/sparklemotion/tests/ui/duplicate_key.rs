use sparklemotion::html;

fn main() {
    let _ = html! {
        <div key={1_u64} key={2_u64} />
    };
}
