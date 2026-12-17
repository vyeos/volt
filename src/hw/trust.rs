//! Checks a downloaded driver before it runs as administrator: its
//! Authenticode signature must be valid and the signer must be NVIDIA.

use std::path::Path;

use anyhow::{Result, bail};

/// The signer every NVIDIA driver package and its setup.exe carry.
const SIGNER: &str = "NVIDIA Corporation";

#[cfg(windows)]
pub fn verify(path: &Path) -> Result<()> {
    let signer = signer(path)?;
    if signer != SIGNER {
        bail!("{} is signed by {signer}, not NVIDIA", path.display());
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn verify(_path: &Path) -> Result<()> {
    bail!("Signature checks need Windows")
}

/// The name of whoever signed the file, if the signature is valid.
#[cfg(windows)]
fn signer(path: &Path) -> Result<String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Security::Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW};
    use windows::Win32::Security::WinTrust::{
        WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_DATA, WINTRUST_DATA_0, WINTRUST_FILE_INFO, WTD_CHOICE_FILE,
        WTD_REVOKE_NONE, WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE, WTHelperGetProvSignerFromChain,
        WTHelperProvDataFromStateData, WinVerifyTrust,
    };
    use windows::core::{HSTRING, PCWSTR};

    let wide = HSTRING::from(path.as_os_str());
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(wide.as_ptr()),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;

    // SAFETY: the structures live until the closing call below, which frees
    // the state WinVerifyTrust keeps between the two calls.
    unsafe {
        let status = WinVerifyTrust(HWND(-1isize as *mut _), &mut action, &mut data as *mut _ as *mut _);
        let name = if status == 0 {
            let prov = WTHelperProvDataFromStateData(data.hWVTStateData);
            let sgnr = if prov.is_null() { std::ptr::null_mut() } else { WTHelperGetProvSignerFromChain(prov, 0, false, 0) };
            if !sgnr.is_null() && (*sgnr).csCertChain > 0 && !(*sgnr).pasCertChain.is_null() {
                let cert = (*(*sgnr).pasCertChain).pCert;
                let mut buf = [0u16; 256];
                let n = CertGetNameStringW(cert, CERT_NAME_SIMPLE_DISPLAY_TYPE, 0, None, Some(&mut buf));
                Some(String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)]))
            } else {
                None
            }
        } else {
            None
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(HWND(-1isize as *mut _), &mut action, &mut data as *mut _ as *mut _);

        match (status, name) {
            (0, Some(name)) => Ok(name),
            (0, None) => bail!("Couldn't read who signed {}", path.display()),
            _ => bail!("{} isn't validly signed; it won't be run", path.display()),
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn reads_a_signer() {
        // notepad.exe is catalog-signed, not embedded-signed, so use a file that
        // carries its own signature: the NVIDIA driver's control library when present.
        let nvml = std::path::Path::new(r"C:\Windows\System32\nvml.dll");
        if nvml.exists() {
            assert_eq!(super::signer(nvml).unwrap(), "NVIDIA Corporation");
        }
        let unsigned = std::env::temp_dir().join("volt-unsigned.exe");
        std::fs::write(&unsigned, b"MZ not really").unwrap();
        assert!(super::verify(&unsigned).is_err());
        let _ = std::fs::remove_file(unsigned);
    }
}
