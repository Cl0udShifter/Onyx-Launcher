use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::error::{CoreError, CoreResult};
use crate::storage::atomic::write_bytes_atomic;

/// Stores sensitive tokens encrypted with Windows DPAPI (current user scope).
#[derive(Clone)]
pub struct SecretStore {
    path: PathBuf,
    lock: Arc<Mutex<()>>,
}

impl SecretStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get(&self, key: &str) -> CoreResult<Option<String>> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| CoreError::storage("secret store mutex poisoned"))?;
        let map = self.read_map_unlocked()?;
        Ok(map.get(key).cloned())
    }

    pub fn set(&self, key: &str, value: &str) -> CoreResult<()> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| CoreError::storage("secret store mutex poisoned"))?;
        let mut map = self.read_map_unlocked()?;
        map.insert(key.to_string(), value.to_string());
        self.write_map_unlocked(&map)
    }

    pub fn remove(&self, key: &str) -> CoreResult<()> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| CoreError::storage("secret store mutex poisoned"))?;
        let mut map = self.read_map_unlocked()?;
        if map.remove(key).is_some() {
            self.write_map_unlocked(&map)?;
        }
        Ok(())
    }

    fn read_map_unlocked(&self) -> CoreResult<HashMap<String, String>> {
        if !self.path.exists() {
            return Ok(HashMap::new());
        }
        let ciphertext = std::fs::read(&self.path)?;
        if ciphertext.is_empty() {
            return Ok(HashMap::new());
        }
        let plaintext = unprotect_bytes(&ciphertext)?;
        let map: HashMap<String, String> = serde_json::from_slice(&plaintext)?;
        Ok(map)
    }

    fn write_map_unlocked(&self, map: &HashMap<String, String>) -> CoreResult<()> {
        let plaintext = serde_json::to_vec(map)?;
        let ciphertext = protect_bytes(&plaintext)?;
        write_bytes_atomic(&self.path, &ciphertext)
    }
}

#[cfg(windows)]
pub fn protect_bytes(plaintext: &[u8]) -> CoreResult<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(plaintext.len())
            .map_err(|_| CoreError::storage("secret payload too large for DPAPI"))?,
        pbData: plaintext.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };

    // SAFETY: `input` points to valid slice memory for the duration of the call;
    // `output.pbData` is freed with `LocalFree` immediately after copying.
    let ok = unsafe {
        CryptProtectData(
            &input,
            null(),
            null(),
            null_mut(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(CoreError::storage(format!(
            "Windows DPAPI CryptProtectData failed: {}",
            std::io::Error::last_os_error()
        )));
    }

    let bytes = unsafe {
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let copied = slice.to_vec();
        LocalFree(output.pbData as *mut _);
        copied
    };
    Ok(bytes)
}

#[cfg(windows)]
pub fn unprotect_bytes(ciphertext: &[u8]) -> CoreResult<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(ciphertext.len())
            .map_err(|_| CoreError::storage("DPAPI ciphertext too large"))?,
        pbData: ciphertext.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: null_mut(),
    };

    // SAFETY: `input` points to valid slice memory; `output.pbData` is freed with `LocalFree`.
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            null_mut(),
            null(),
            null_mut(),
            null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(CoreError::storage(format!(
            "Windows DPAPI CryptUnprotectData failed: {}",
            std::io::Error::last_os_error()
        )));
    }

    let bytes = unsafe {
        let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
        let copied = slice.to_vec();
        LocalFree(output.pbData as *mut _);
        copied
    };
    Ok(bytes)
}

#[cfg(not(windows))]
pub fn protect_bytes(_plaintext: &[u8]) -> CoreResult<Vec<u8>> {
    Err(CoreError::storage(
        "DPAPI secret protection is only implemented for Windows",
    ))
}

#[cfg(not(windows))]
pub fn unprotect_bytes(_ciphertext: &[u8]) -> CoreResult<Vec<u8>> {
    Err(CoreError::storage(
        "DPAPI secret decryption is only implemented for Windows",
    ))
}
