fn main() {
    // Icona, manifest (DPI PerMonitorV2, Common Controls v6) e version info nell'eseguibile.
    println!("cargo:rerun-if-changed=assets/spritzer.rc");
    println!("cargo:rerun-if-changed=assets/spritzer.manifest");
    println!("cargo:rerun-if-changed=assets/spritzer.ico");
    embed_resource::compile("assets/spritzer.rc", embed_resource::NONE) 
        .manifest_required()
        .unwrap();
}
