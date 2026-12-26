use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ui_dir = manifest_dir.join("../../assets/ui");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    let mut code = String::new();
    for (ident, filename) in [
        ("GEAR_ART", "gear-art.zip"),
        ("SKILL_ART", "skill-art.zip"),
        ("EFFECT_ART", "effect-art.zip"),
    ] {
        let path = ui_dir.join(filename);
        println!("cargo:rerun-if-changed={}", path.display());
        if path.is_file() {
            let escaped = path.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
            code.push_str(&format!(
                "const {ident}: &[u8] = include_bytes!(\"{escaped}\");\n"
            ));
        } else {
            code.push_str(&format!("const {ident}: &[u8] = &[];\n"));
        }
    }

    fs::write(out_dir.join("art_packs.rs"), code).expect("write art_packs.rs");
}
