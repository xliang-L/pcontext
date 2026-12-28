//! Embed one gzip-compressed copy. Recompile the daemon if Trunk changes the distribution.
use flate2::{write::GzEncoder, Compression};
use std::{env, fs, io::Write, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=ui-dist");
    let dist = PathBuf::from("ui-dist");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut files: Vec<_> = fs::read_dir(&dist)
        .into_iter()
        .flatten()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            matches!(
                p.extension().and_then(|s| s.to_str()),
                Some("html" | "wasm" | "js" | "css" | "svg" | "png" | "ico" | "woff2")
            )
        })
        .collect();
    files.sort();
    let full = dist.join("index.html").is_file()
        && ["wasm", "js", "css"].iter().all(|ext| {
            files
                .iter()
                .any(|p| p.extension().is_some_and(|e| e == *ext))
        });
    if !full {
        let hint="Build the PContext UI first with ./scripts/build.sh or (cd crates/pcontext-ui && trunk build --release --locked).";
        if env::var("PROFILE").as_deref() == Ok("release")
            && env::var_os("PCONTEXT_CLI_ONLY").is_none()
        {
            panic!("{hint} Set PCONTEXT_CLI_ONLY=1 only for an intentionally headless build.");
        }
        println!("cargo:warning={hint}");
    }
    println!("cargo:rerun-if-env-changed=PCONTEXT_CLI_ONLY");
    if files.is_empty() {
        // A fresh checkout has no Trunk output. Let the daemon serve its setup page.
        fs::write(
            out.join("web.rs"),
            "fn embedded_ui(_: &str) -> Option<&'static [u8]> { None }\n",
        )
        .unwrap();
        return;
    }
    let mut code =
        String::from("fn embedded_ui(path: &str) -> Option<&'static [u8]> {\n match path {\n");
    for (i, path) in files.iter().enumerate() {
        let filename = path.file_name().unwrap().to_str().unwrap();
        let output = out.join(format!("web-{i}.gz"));
        let mut encoder =
            GzEncoder::new(fs::File::create(&output).unwrap(), Compression::default());
        encoder.write_all(&fs::read(path).unwrap()).unwrap();
        encoder.finish().unwrap();
        code.push_str(&format!(
            "{filename:?} => Some(include_bytes!({output:?})),\n"
        ));
    }
    code.push_str("_=>None, } }\n");
    fs::write(out.join("web.rs"), code).unwrap();
}
