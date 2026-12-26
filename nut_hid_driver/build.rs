#[path = "../version_info.rs"]
mod version_info;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    wdk_build::configure_wdk_binary_build()?;
    version_info::compile("NUT HID Bridge driver")?;
    Ok(())
}
