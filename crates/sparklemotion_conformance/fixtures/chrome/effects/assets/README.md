threecolors.png comes from web-platform-tests (images/), under LICENSE-WPT.md. text.html
uses the WPT copy of Ahem, ../../wpt/fonts/Ahem.ttf, which is kept out of git with every font
file; `cargo run -p sparklemotion_conformance --bin fetch_wpt_fonts` restores it.
