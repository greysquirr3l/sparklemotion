use sparklemotion::html_document;

fn main() {
    let _page = html_document! { <script>"alert(1)"</script> };
}
