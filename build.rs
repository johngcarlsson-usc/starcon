// Embeds the trained-AI policies (assets/ai/*.pol, written by
// tools/train/export_policy.py) into the binary, so every target (wasm
// included) has the same policy bank at startup with no async loading.
use std::{env, fs, path::Path};

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/ai");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut entries: Vec<(String, String)> = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "pol") {
                println!("cargo:rerun-if-changed={}", p.display());
                let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
                entries.push((stem, p.display().to_string()));
            }
        }
    }
    entries.sort();
    let mut out = String::from("pub static EMBEDDED_POLICIES: &[(&str, &[u8])] = &[\n");
    for (stem, path) in &entries {
        out.push_str(&format!("    ({stem:?}, include_bytes!({path:?})),\n"));
    }
    out.push_str("];\n");
    let dest = Path::new(&env::var("OUT_DIR").unwrap()).join("ai_policies.rs");
    fs::write(dest, out).unwrap();
}
