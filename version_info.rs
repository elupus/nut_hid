use winresource::{VersionInfo, WindowsResource};

/// Adds the details windows shows in the properties of a file
pub fn compile(description: &str) -> std::io::Result<()> {
    println!("cargo::rerun-if-changed=../version_info.rs");
    println!("cargo::rerun-if-env-changed=NUT_HID_VERSION");
    let version = std::env::var("NUT_HID_VERSION").unwrap_or("dev".into());
    let number = version
        .split(['.', '-'])
        .map_while(|part| part.parse::<u16>().ok())
        .chain(std::iter::repeat(0))
        .take(4)
        .fold(0, |number, part| number << 16 | u64::from(part));

    WindowsResource::new()
        .set("ProductName", "NUT HID Bridge")
        .set("FileDescription", description)
        .set("CompanyName", "MLC Microline Consulting AB")
        .set("ProductVersion", &version)
        .set("FileVersion", &version)
        .set_version_info(VersionInfo::PRODUCTVERSION, number)
        .set_version_info(VersionInfo::FILEVERSION, number)
        .compile()
}
