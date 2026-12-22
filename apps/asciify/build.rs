use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons/asciify.ico");
    println!("cargo:rerun-if-env-changed=RC");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    // RC can find a relative icon even in a checkout with non-ASCII path components.
    fs::copy("../../assets/icons/asciify.ico", out.join("asciify.ico")).unwrap();
    let version = env!("CARGO_PKG_VERSION");
    let digits = format!(
        "{},{},{},0",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        env!("CARGO_PKG_VERSION_PATCH")
    );
    fs::write(
        out.join("app.rc"),
        format!(
            r#"
1 ICON "asciify.ico"
1 VERSIONINFO
FILEVERSION {digits}
PRODUCTVERSION {digits}
FILEOS 0x40004
FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904b0"
  BEGIN
   VALUE "FileDescription", "ASCIIfy live ASCII wallpaper"
   VALUE "ProductName", "ASCIIfy"
   VALUE "ProductVersion", "{version}"
   VALUE "FileVersion", "{version}"
   VALUE "OriginalFilename", "asciify.exe"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x409, 1200
 END
END
"#
        ),
    )
    .unwrap();
    let rc = env::var_os("RC")
        .map(PathBuf::from)
        .or_else(|| {
            let sdk = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
            fs::read_dir(sdk)
                .ok()?
                .flatten()
                .map(|d| d.path().join("x64/rc.exe"))
                .filter(|p| p.is_file())
                .max()
        })
        .unwrap_or_else(|| "rc.exe".into());
    let status = Command::new(rc)
        .current_dir(&out)
        .args(["/nologo", "/fo", "app.res", "app.rc"])
        .status()
        .expect("Windows SDK rc.exe required, or set RC");
    assert!(status.success(), "Could not build Windows icon resource");
    println!(
        "cargo:rustc-link-arg-bin=asciify={}",
        out.join("app.res").display()
    );
}
