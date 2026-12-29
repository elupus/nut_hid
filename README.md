# NUT HID Bridge

Shows a UPS from a [Network UPS Tools (NUT)](https://networkupstools.org/) server as a battery in
Windows, so Windows can shut down by itself when the power is out.

It consists of a User-Mode Driver Framework (UMDF) driver, which looks like a UPS with a HID
(USB) connection to Windows, and a command line tool to install and configure it.

## Features

- UMDF HID driver for Windows
- Supports multiple backends:
  - NUT network backend (connects to a NUT server)
  - Dummy backend (for testing)
  - Mini backend (minimal implementation)
- CLI utility for creating and managing virtual HID devices
- Device property configuration via CLI and INF

## Installation

1. **Trust the certificate:**

   Releases are signed with a self-signed certificate. GitHub
   [creates a new one for every build](https://github.com/elupus/nut_hid/blob/main/.github/workflows/ci.yml)
   and deletes its private key right after signing, so nothing else can be signed with it later.

   Unpack the release, then in an administrator command prompt in that folder:

   ```bat
   certutil -addstore Root nut_hid_cert.cer
   certutil -addstore TrustedPublisher nut_hid_cert.cer
   ```

   This computer then trusts that certificate, which was only used for this release. To undo it, use
   the version you installed:

   ```bat
   certutil -delstore Root "NUT HID Bridge v1.2.3"
   certutil -delstore TrustedPublisher "NUT HID Bridge v1.2.3"
   ```

2. **Install the driver:**

   ```bat
   nut_hid_cli install
   ```

3. **Set up the virtual battery:**

   ```bat
   nut_hid_cli config --backend nut --host <NUT_HOST> --port <NUT_PORT>
   ```

   The battery is kept after a restart. Run `config` again to change its settings, or
   `nut_hid_cli reload` to restart it with the same settings.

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

5. **Remove the virtual battery:**

   ```bat
   nut_hid_cli delete
   ```

6. **Remove the virtual battery and the driver:**

   ```bat
   nut_hid_cli uninstall
   ```

## If the computer keeps shutting down

If the UPS or the NUT server keeps reporting a critical battery or a forced shutdown, Windows can
shut down again soon after each start. To stop it:

1. Start Windows in Safe Mode, or without a network connection so the driver can't reach the NUT
   server.
2. Run `nut_hid_cli delete` as administrator.
3. Start Windows normally. When the UPS and the NUT server are back to normal, run `config` again.

## Contributing

See [CONTRIBUTING.md](https://github.com/elupus/nut_hid/blob/main/CONTRIBUTING.md) for how to build it.

## License

This project is licensed under the [Apache License 2.0](LICENSE).

## Credits

- Joakim Plate
- [Network UPS Tools (NUT)](https://networkupstools.org/)
- [windows-drivers-rs](https://github.com/microsoft/windows-drivers-rs)

---