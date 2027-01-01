use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets/rocketviewer.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // rc.exe is a host tool. Its .res output works for x64 and ARM64.
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let resource = out.join("rocketviewer.res");
    let script = out.join("rocketviewer.rc");
    let version = env!("CARGO_PKG_VERSION");
    let numeric = version.replace('.', ",");
    fs::write(
        &script,
        format!(
            r#"
1 ICON "assets\\rocketviewer.ico"
1 VERSIONINFO
FILEVERSION {numeric},0
PRODUCTVERSION {numeric},0
FILEOS 0x40004
FILETYPE 1
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904B0"
  BEGIN
   VALUE "CompanyName", "srad\0"
   VALUE "FileDescription", "RocketViewer\0"
   VALUE "ProductName", "RocketViewer\0"
   VALUE "OriginalFilename", "rocketviewer.exe\0"
   VALUE "FileVersion", "{version}\0"
   VALUE "ProductVersion", "{version}\0"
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

    println!("cargo:rerun-if-env-changed=RC");
    let rc = env::var_os("RC").map(PathBuf::from).unwrap_or_else(|| {
        let root = env::var_os("WindowsSdkDir")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env::var_os("ProgramFiles(x86)").unwrap_or_default())
                    .join("Windows Kits/10")
            });
        fs::read_dir(root.join("bin"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|dir| dir.path().join("x64/rc.exe"))
            .filter(|file| file.is_file())
            .max()
            .unwrap_or_else(|| "rc.exe".into())
    });
    let status = Command::new(rc)
        .args(["/nologo", "/fo"])
        .arg(&resource)
        .arg(script)
        .status()
        .expect("Install Windows SDK or set RC to its resource compiler");
    assert!(status.success(), "RocketViewer resource compilation failed");
    println!(
        "cargo:rustc-link-arg-bin=rocketviewer={}",
        resource.display()
    );
}
