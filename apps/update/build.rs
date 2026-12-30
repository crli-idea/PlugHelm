use std::{env, path::PathBuf, process::Command};

fn main() {
    for file in [
        "layout.rc",
        "update.rc",
        "../../resources/icon.ico",
        "update.manifest",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    let msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(if msvc {
        "update.res"
    } else {
        "update.o"
    });
    let status = if msvc {
        Command::new("rc.exe")
            .args(["/nologo", "/c65001", "/fo"])
            .arg(&out)
            .arg("update.rc")
            .status()
    } else {
        Command::new("windres")
            .args(["-c", "65001", "-O", "coff", "update.rc"])
            .arg(&out)
            .status()
    };
    assert!(status.expect("Windows resource compiler").success());
    println!("cargo:rustc-link-arg={}", out.display());
}
