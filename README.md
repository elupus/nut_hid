# NUT HID

NUT HID is a Windows User-Mode Driver Framework (UMDF) HID driver and utilities for exposing [Network UPS Tools (NUT)](https://networkupstools.org/) devices as HID devices on Windows. This allows Windows to interact with UPS devices managed by NUT as if they were native HID UPS devices.

## Features

- UMDF HID driver for Windows
- Supports multiple backends:
  - NUT network backend (connects to a NUT server)
  - Dummy backend (for testing)
  - Mini backend (minimal implementation)
- CLI utility for creating and managing virtual HID devices
- Device property configuration via CLI and INF

## Project Structure

```
nut_hid/                # Main driver crate (UMDF HID driver)
nut_hid_device/         # Device backend implementations (NUT, dummy, mini)
nut_hid_cli/            # CLI utility for device creation and property management
scripts/                # Deployment and installation scripts
src/                    # Driver source code
```

## Building

1. **Prerequisites:**
   - Rust stable toolchain (1.91 or later)
   - Windows Driver Kit (WDK)
   - [windows-drivers-rs](https://github.com/microsoft/windows-drivers-rs) dependencies
   - [cargo-wdk](https://crates.io/crates/cargo-wdk): `cargo install cargo-wdk --locked`

2. **Build the driver and CLI:**


   Ensure you have activated a WDK build shell, then from the repository root:
   ```bat
   cargo wdk build
   ```

   The signed driver package is written to `target\debug\nut_hid_driver_package`.

## Installation

1. **Trust the test certificate:**

   Releases are signed with a test certificate, which is different for every release. Unpack the
   release, then from an administrator prompt in that folder:

   ```bat
   certutil -addstore Root WDRLocalTestCert.cer
   certutil -addstore TrustedPublisher WDRLocalTestCert.cer
   ```

   This computer then trusts everything signed with that certificate. To undo it, run
   `certutil -delstore` with the same store names and the certificate's serial number.

2. **Install the driver:**

   ```bat
   nut_hid_cli install
   ```

3. **Add a virtual device:**

   ```bat
   nut_hid_cli create --backend nut --host <NUT_HOST> --port <NUT_PORT>
   ```

   The device is kept after a restart. Run `create` again to change its settings.

   Add `--username <NUT_USER>` to log in to the NUT server. Its primary then waits
   `HOSTSYNC` seconds before it cuts the power, so set that to longer than this computer needs
   to shut down. The user needs `upsmon secondary` in `upsd.users`. The password is sent unencrypted over the network.

4. **Check that it works:**

   ```bat
   nut_hid_cli status
   ```

   Windows decides what happens when the battery is critical. `status` warns if this computer
   isn't set to shut down or hibernate then, and shows how to change it.

   If something is wrong, `nut_hid_cli report > report.txt` collects what is useful for a bug
   report. It has no passwords, and serial numbers are hidden, but look through it before you
   share it. It does have the names of your NUT server and NUT user.

5. **Remove the virtual device:**

   ```bat
   nut_hid_cli delete
   ```

6. **Remove the device and the driver:**

   ```bat
   nut_hid_cli uninstall
   ```

## Usage

- The CLI utility (`nut_hid_cli`) can be used to create a virtual HID device with configurable properties.
- The driver will communicate with the specified backend (e.g., a NUT server) and expose UPS information to Windows as a HID device.

## Configuration

- Device properties such as backend, host, and port can be set via CLI arguments

## License

This project is licensed under the [Apache License 2.0](LICENSE).

## Credits

- Joakim Plate
- [Network UPS Tools (NUT)](https://networkupstools.org/)
- [windows-drivers-rs](https://github.com/microsoft/windows-drivers-rs)

---