//! The version and the commit this build comes from, for bug reports.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        let sim = std::env::var("TARGET").unwrap().ends_with("-sim");
        let sdk = if sim { "iphonesimulator" } else { "iphoneos" };
        let triple = if sim { "arm64-apple-ios16.0-simulator" } else { "arm64-apple-ios16.0" };
        let host = "../../packaging/ipad/Host.m";
        let object = format!("{}/Host.o", std::env::var("OUT_DIR").unwrap());
        println!("cargo:rerun-if-changed={host}");
        println!("cargo:rerun-if-changed=../../packaging/ipad/GLView.h");
        assert!(
            std::process::Command::new("xcrun")
                .args(["--sdk", sdk, "clang", "-target", triple, "-fobjc-arc", "-fmodules", "-c", host, "-o", &object])
                .status()
                .unwrap()
                .success()
        );
        println!("cargo:rustc-link-arg-bin=smr-game={object}");
        println!("cargo:rustc-link-arg-bin=smr-game=-Wl,-rpath,@executable_path/Frameworks");
        for framework in ["UIKit", "OpenGLES", "Foundation", "QuartzCore", "UniformTypeIdentifiers"] {
            println!("cargo:rustc-link-lib=framework={framework}");
        }
    }
    let hash = std::process::Command::new("git")
        .args(["describe", "--always", "--dirty", "--exclude=*"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map_or_else(|| "unknown".into(), |o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    println!("cargo:rustc-env=SMR_BUILD={} ({hash})", env!("CARGO_PKG_VERSION"));
    println!("cargo:rerun-if-changed=../../.git/logs/HEAD");
    println!("cargo:rerun-if-changed=src");
}
