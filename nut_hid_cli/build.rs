#[path = "../version_info.rs"]
mod version_info;

fn main() -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=build.rs");
    version_info::compile("NUT HID Bridge command line tool")
}
