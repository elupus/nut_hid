use std::process::Command;

use nut_hid_device::constants::COMMIT;
use rups::blocking::Connection;
use rups::{ClientError, ConfigBuilder};
use windows::core::Result;

use crate::battery;
use crate::status::{self, DevNode};

const SCRIPT: &str = include_str!("report.ps1");

/// Nut also lists the settings of its driver, which can be things like snmp passwords
const PRIVATE_VARIABLES: [&str; 9] = [
    "serial",
    "password",
    "community",
    "secname",
    "login",
    "username",
    "contact",
    "location",
    "macaddr",
];

fn is_private(variable: &str) -> bool {
    let variable = variable.to_lowercase();
    PRIVATE_VARIABLES.iter().any(|name| variable.contains(name))
}

fn print_server(host: String, port: u16) -> std::result::Result<(), ClientError> {
    let config = ConfigBuilder::new()
        .with_host((host, port).try_into()?)
        .build();
    let mut connection = Connection::new(&config)?;

    match connection.get_server_version() {
        Ok(version) => println!("{version}"),
        Err(err) => println!("Can't read the version: {err}"),
    }
    for (index, (name, _)) in connection.list_ups()?.iter().enumerate() {
        let used = if index == 0 { " (used)" } else { "" };
        println!("\n[{name}]{used}");
        match connection.list_vars(name) {
            Ok(variables) => {
                for variable in variables {
                    let value = if is_private(variable.name()) {
                        "(hidden)".into()
                    } else {
                        variable.value()
                    };
                    println!("{}: {value}", variable.name());
                }
            }
            Err(err) => println!("Can't read the variables: {err}"),
        }
    }
    connection.close()
}

pub fn report() -> Result<()> {
    println!("== nut_hid_cli {} ({COMMIT})", env!("CARGO_PKG_VERSION"));
    status::status()?;

    println!("\n== Windows battery settings");
    battery::print_settings();

    println!("\n== NUT server");
    match DevNode::find().and_then(|device| device.server()) {
        Some((host, port)) => {
            if let Err(err) = print_server(host, port) {
                println!("Failed: {err}");
            }
        }
        None => println!("not used"),
    }

    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .status()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_variables_are_hidden() {
        for name in [
            "ups.serial",
            "device.serial",
            "battery.mfr.serial",
            "driver.parameter.community",
            "driver.parameter.authPassword",
            "driver.parameter.secName",
            "device.macaddr",
        ] {
            assert!(is_private(name), "{name}");
        }
        for name in ["ups.status", "battery.charge", "driver.parameter.port"] {
            assert!(!is_private(name), "{name}");
        }
    }
}
