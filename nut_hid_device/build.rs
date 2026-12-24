use std::path::Path;
use std::process::Command;

fn main() {
    let log = "../.git/logs/HEAD";
    if Path::new(log).exists() {
        println!("cargo::rerun-if-changed={log}");
    }
    for path in [
        "build.rs",
        "src",
        "../nut_hid_driver/src",
        "../nut_hid_cli/src",
    ] {
        println!("cargo::rerun-if-changed={path}");
    }

    let commit = Command::new("git")
        .args(["describe", "--always", "--dirty", "--exclude=*"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .unwrap_or("unknown".into());
    println!("cargo::rustc-env=NUT_HID_COMMIT={}", commit.trim());

    println!("cargo::rerun-if-env-changed=NUT_HID_VERSION");
    let version = std::env::var("NUT_HID_VERSION").unwrap_or("dev".into());
    println!("cargo::rustc-env=NUT_HID_VERSION={version}");
}
