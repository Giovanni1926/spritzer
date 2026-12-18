fn main() {
    // Le risorse Win32 servono solo all'eseguibile Windows (anche ARM64).
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    // Icona, manifest (DPI PerMonitorV2, Common Controls v6) e version info nell'eseguibile GUI;
    // `spritzer-sql` è un eseguibile console e non li riceve.
    println!("cargo:rerun-if-changed=assets/spritzer.rc");
    println!("cargo:rerun-if-changed=assets/spritzer.manifest");
    println!("cargo:rerun-if-changed=assets/spritzer.ico");
    embed_resource::compile_for("assets/spritzer.rc", &["spritzer"], embed_resource::NONE)
        .manifest_required()
        .unwrap();
}
