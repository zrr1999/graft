use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ui_src = manifest_dir.join("../../web/dist/index.html");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let ui_dst = out_dir.join("graft_ui.html");

    println!("cargo:rerun-if-changed={}", ui_src.display());
    if ui_src.is_file() {
        fs::copy(&ui_src, &ui_dst).expect("copy web/dist/index.html");
    } else {
        fs::write(
            &ui_dst,
            "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Graft</title></head><body data-graft-ui=\"fallback\"><p>Web dashboard not built yet. Run <code>cd web &amp;&amp; npm run build</code> before building graft-cli.</p></body></html>\n",
        )
        .expect("write fallback graft_ui.html");
    }
}
