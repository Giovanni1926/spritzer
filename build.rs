fn main() {
    // Le risorse Win32 servono solo all'eseguibile Windows (anche ARM64).
    if std::env::var("CARGO_CFG_WINDOWS").is_err() {
        return;
    }
    // Icona, manifest (DPI PerMonitorV2, Common Controls v6) e version info nell'eseguibile.
    println!("cargo:rerun-if-changed=assets/spritzer.rc");
    println!("cargo:rerun-if-changed=assets/spritzer.manifest");
    println!("cargo:rerun-if-changed=assets/spritzer.ico");
    embed_resource::compile("assets/spritzer.rc", embed_resource::NONE) 
        .manifest_required()
        .unwrap();
    oracle_helper();
}

/// Helper .NET per Oracle (src/boundary/system/sql_oracle.rs): compilato con il csc.exe di
/// .NET Framework 4, che c'è in ogni Windows (anche sui runner di GitHub). Finisce in OUT_DIR
/// (percorso passato al programma con `SPRITZER_ORACLE_HELPER`) e accanto a spritzer.exe nella
/// cartella del profilo (target\<profilo>), da cui lo prende scripts/package.ps1.
fn oracle_helper() {
    use std::path::PathBuf;
    let src = "tools/oracle-helper/SpritzerOracle.cs";
    println!("cargo:rerun-if-changed={src}");
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let csc = ["Framework64", "Framework"]
        .iter()
        .map(|f| PathBuf::from(&windir).join("Microsoft.NET").join(f).join("v4.0.30319").join("csc.exe"))
        .find(|p| p.is_file());
    let Some(csc) = csc else {
        println!("cargo:warning=csc.exe di .NET Framework non trovato: niente helper Oracle (spritzer-oracle.exe)");
        return;
    };
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let exe = out_dir.join("spritzer-oracle.exe");
    let status = std::process::Command::new(&csc)
        .args(["/nologo", "/codepage:65001", "/optimize+", "/target:exe", "/platform:anycpu", "/r:System.Web.Extensions.dll", "/r:System.Data.dll"])
        .arg(format!("/out:{}", exe.display()))
        // Percorso assoluto con \ : csc prende le / come opzioni.
        .arg(PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("tools").join("oracle-helper").join("SpritzerOracle.cs"))
        .status();
    if !matches!(status, Ok(s) if s.success()) {
        panic!("compilazione di {src} con {} non riuscita", csc.display());
    }
    println!("cargo:rustc-env=SPRITZER_ORACLE_HELPER={}", exe.display());
    // OUT_DIR = target\<profilo>\build\spritzer…\out (più o meno livelli secondo la versione di
    // cargo): spritzer.exe sta nella cartella che contiene `build`.
    if let Some(profile_dir) = out_dir.ancestors().find(|a| a.file_name().is_some_and(|n| n == "build")).and_then(|b| b.parent()) {
        let _ = std::fs::copy(&exe, profile_dir.join("spritzer-oracle.exe"));
    }
}
