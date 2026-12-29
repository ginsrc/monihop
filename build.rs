use std::{env, fs, path::PathBuf, process::Command};

#[path = "src/ui/icon_art.rs"]
mod icon_art;

fn resource_compiler() -> PathBuf {
    if let Some(folder) = env::var_os("WindowsSdkVerBinPath") {
        let rc = PathBuf::from(folder).join("x64/rc.exe");
        if rc.is_file() {
            return rc;
        }
    }
    if let Some(folder) = env::var_os("ProgramFiles(x86)") {
        let bin = PathBuf::from(folder).join("Windows Kits/10/bin");
        if let Ok(entries) = fs::read_dir(bin)
            && let Some(rc) = entries
                .flatten()
                .map(|entry| entry.path().join("x64/rc.exe"))
                .filter(|path| path.is_file())
                .max()
        {
            return rc;
        }
    }
    PathBuf::from("rc.exe")
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/ui/icon_art.rs");
    println!("cargo:rerun-if-env-changed=WindowsSdkVerBinPath");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("MoniHop.ico"), icon_art::ico()).expect("generate MoniHop shell icon");
    let ver = env!("CARGO_PKG_VERSION");
    let numeric = ver.split('-').next().unwrap().replace('.', ",");
    let resource = format!(
        r#"101 ICON "MoniHop.ico"
1 VERSIONINFO
FILEVERSION {numeric},0
PRODUCTVERSION {numeric},0
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "ProductName", "MoniHop"
      VALUE "FileDescription", "MoniHop for Windows (Rust)"
      VALUE "ProductVersion", "{ver}"
      VALUE "FileVersion", "{ver}"
      VALUE "OriginalFilename", "monihop-rust.exe"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0409, 1200
  END
END
"#
    );
    fs::write(out.join("app.rc"), resource).expect("write Windows resources");
    let status = Command::new(resource_compiler())
        .current_dir(&out)
        .args(["/nologo", "/foapp.res", "app.rc"])
        .status()
        .expect("Windows SDK resource compiler rc.exe is required");
    assert!(status.success(), "Windows resource compilation failed");
    println!(
        "cargo:rustc-link-arg-bin=monihop-rust={}",
        out.join("app.res").display()
    );
}
