fn main() {
    // The CouchMode installer that this setup app carries. CI points CM_PAYLOAD at the
    // freshly built NSIS installer; local checks get an empty placeholder.
    println!("cargo:rerun-if-env-changed=CM_PAYLOAD");
    let payload = match std::env::var("CM_PAYLOAD") {
        Ok(p) if !p.is_empty() => p,
        _ => {
            let p = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("empty-payload.exe");
            std::fs::write(&p, b"").unwrap();
            p.display().to_string()
        }
    };
    println!("cargo:rerun-if-changed={payload}");
    println!("cargo:rustc-env=CM_PAYLOAD_PATH={payload}");
    tauri_build::build()
}
