# Contributing

## Project structure

```
nut_hid_driver/         # UMDF HID driver
nut_hid_device/         # HID descriptor and backends (NUT, dummy, mini)
nut_hid_cli/            # CLI to install the driver and manage the device
scripts/                # Script to copy a build to a test computer
version_info.rs         # File details of the driver and CLI, used by their build scripts
```

## Building

1. **Prerequisites:**
   - Rust stable toolchain (1.91 or later)
   - Windows Driver Kit (WDK)
   - LLVM, needed by [windows-drivers-rs](https://github.com/microsoft/windows-drivers-rs)
   - [cargo-wdk](https://crates.io/crates/cargo-wdk): `cargo install cargo-wdk --locked`

2. **Build the driver and CLI:**

   ```bat
   cargo wdk build
   ```

   The driver package is written to `target\debug\nut_hid_driver_package`, and is signed with a
   test certificate that is created the first time you build.

3. **Run the tests:**

   ```bat
   cargo test -p nut_hid_device -p nut_hid_cli
   ```

## Releasing

Publish a release on GitHub with a new tag like `v1.2.3` or `v1.2.3-beta.1`. The version is taken
from the tag, and the package is added to the release once it is built.
