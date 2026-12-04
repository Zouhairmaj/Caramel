//! Ensures `web/dist` exists before `rust-embed` compiles, so bare `cargo test`
//! builds succeed even when Node.js / pnpm has not built the frontend yet.

use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set"));
    let dist_dir = manifest_dir.join("../../web/dist");
    let index_html = dist_dir.join("index.html");

    println!("cargo:rerun-if-changed={}", dist_dir.display());

    if !index_html.exists() {
        fs::create_dir_all(&dist_dir).expect("failed to create placeholder web/dist directory");
        fs::write(
            &index_html,
            r#"<!doctype html>
<html lang="en">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <title>Caramel</title>
  </head>
  <body>
    <div id="root">Caramel Web UI has not been built yet. Run `pnpm --dir web build`.</div>
  </body>
</html>
"#,
        )
        .expect("failed to write placeholder web/dist/index.html");
    }
}
