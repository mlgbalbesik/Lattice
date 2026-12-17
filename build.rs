use std::{env, path::PathBuf, process::Command};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for name in [
        "packaging/lattice.ico",
        "packaging/lattice.rc",
        "packaging/windows.manifest",
    ] {
        println!("cargo:rerun-if-changed={name}");
    }
    let (binary, mut command) = if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        let path = out.join("lattice.res");
        let mut command = Command::new("rc.exe");
        command
            .arg("/nologo")
            .arg("/fo")
            .arg(&path)
            .arg("packaging/lattice.rc");
        (path, command)
    } else {
        let path = out.join("lattice.o");
        let mut command = Command::new(
            env::var_os("WINDRES").unwrap_or_else(|| "x86_64-w64-mingw32-windres".into()),
        );
        command
            .args(["-i", "packaging/lattice.rc", "-O", "coff", "-o"])
            .arg(&path);
        (path, command)
    };
    assert!(
        command
            .status()
            .expect("Windows resource compiler required")
            .success()
    );
    println!("cargo:rustc-link-arg={}", binary.display());
}
