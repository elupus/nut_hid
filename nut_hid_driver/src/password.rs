use std::slice;

use windows::Win32::Foundation::{ERROR_INVALID_DATA, HLOCAL};
use windows::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
};
use windows::core::{Owned, Result};
use windows_registry::LOCAL_MACHINE;

use crate::constants::{PASSWORD_KEY, PASSWORD_VALUE};

/// Read the password stored by the cli
pub fn read() -> Result<String> {
    let data = LOCAL_MACHINE
        .open(PASSWORD_KEY)?
        .get_bytes(PASSWORD_VALUE)?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )?;
        let _free = Owned::new(HLOCAL(output.pbData.cast()));
        let password = slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        String::from_utf8(password).map_err(|_| ERROR_INVALID_DATA.to_hresult().into())
    }
}
