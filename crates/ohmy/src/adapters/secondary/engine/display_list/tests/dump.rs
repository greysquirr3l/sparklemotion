use super::support::{build, items};

#[test]
fn dump_for_inspection() {
    let b = build(
        "<body><div id=a style='width:50px;height:20px;background:#f00;border:2px solid blue;border-radius:4px;box-shadow:1px 2px 3px rgba(0,0,0,.5)'>hi <b style='text-decoration:underline'>there</b></div></body>",
        "html,body{margin:0}",
    );
    for i in items(&b) {
        println!("{i:?}");
    }
    println!("{:?}", b.diagnostics);
}
