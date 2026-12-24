use std::io::{self, IsTerminal};
use std::slice;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER, HLOCAL};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_LOCAL_MACHINE, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Registry::{
    HKEY, HKEY_LOCAL_MACHINE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, RegCreateKeyExW,
};
use windows::core::{Error, HSTRING, Owned, PCWSTR, Result, w};
use windows_registry::{Key, LOCAL_MACHINE, Type};

use crate::constants::{PASSWORD_KEY, PASSWORD_VALUE};

/// Full access for system and administrators, read access for the account of the driver
const PASSWORD_ACCESS: PCWSTR = w!("D:P(A;;KA;;;SY)(A;;KA;;;BA)(A;;KR;;;LS)");

pub fn read() -> Result<String> {
    let line = if io::stdin().is_terminal() {
        rpassword::prompt_password("Password: ")?
    } else {
        let mut line = String::new();
        io::stdin().read_line(&mut line)?;
        line
    };
    let password = line.trim_end_matches(['\r', '\n']);
    if password.is_empty() {
        return Err(Error::new(
            ERROR_INVALID_PARAMETER.to_hresult(),
            "No password given",
        ));
    }
    Ok(password.into())
}

fn encrypt(password: &str) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: password.len() as u32,
        pbData: password.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_LOCAL_MACHINE | CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )?;
        let _free = Owned::new(HLOCAL(output.pbData.cast()));
        Ok(slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec())
    }
}

pub fn store(password: &str) -> Result<()> {
    let data = encrypt(password)?;

    // The access is only set on new keys
    remove()?;

    let mut descriptor = PSECURITY_DESCRIPTOR::default();
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PASSWORD_ACCESS,
            SDDL_REVISION_1,
            &mut descriptor,
            None,
        )?;
        let _free = Owned::new(HLOCAL(descriptor.0));
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            ..Default::default()
        };

        let mut key = HKEY::default();
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            &HSTRING::from(PASSWORD_KEY),
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            Some(&attributes),
            &mut key,
            None,
        )
        .ok()?;
        Key::from_raw(key.0).set_bytes(PASSWORD_VALUE, Type::Bytes, &data)
    }
}

pub fn remove() -> Result<()> {
    match LOCAL_MACHINE.remove_tree(PASSWORD_KEY) {
        Err(err) if err.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(()),
        result => result,
    }
}
