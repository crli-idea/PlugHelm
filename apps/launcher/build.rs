use std::{env, path::PathBuf, process::Command};

fn main() {
    for file in [
        "layout.rc",
        "mouse.rc",
        "../../resources/icon.ico",
        "tray.manifest",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    let msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(if msvc {
        "mouse.res"
    } else {
        "mouse.o"
    });
    let status = if msvc {
        Command::new("rc.exe")
            .args(["/nologo", "/c65001", "/fo"])
            .arg(&out)
            .arg("mouse.rc")
            .status()
    } else {
        Command::new("windres")
            .args(["-c", "65001", "-O", "coff", "mouse.rc"])
            .arg(&out)
            .status()
    };
    assert!(status.expect("Windows resource compiler").success());
    println!("cargo:rustc-link-arg={}", out.display());
}
