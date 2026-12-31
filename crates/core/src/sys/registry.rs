//! Registry values, read and written whole: a value keeps its type and its
//! exact bytes from backup to restore.

use anyhow::{Context as _, Result, ensure};
use windows::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND, WIN32_ERROR,
};
use windows::Win32::Security::{SE_BACKUP_NAME, SE_RESTORE_NAME};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, HKEY_USERS, KEY_QUERY_VALUE, KEY_READ,
    KEY_SET_VALUE, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_OPEN_CREATE_OPTIONS,
    REG_OPTION_BACKUP_RESTORE, REG_OPTION_NON_VOLATILE, REG_SAM_FLAGS, REG_SZ, REG_VALUE_TYPE,
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyW, RegDeleteValueW, RegEnumValueW, RegOpenKeyExW,
    RegQueryInfoKeyW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use super::process::with_privileges;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hive {
    User,
    Machine,
    /// Every signed-in account's, each under its SID: how an elevated copy
    /// reaches the desktop's user, who may not be its own.
    Accounts,
}

impl Hive {
    fn root(self) -> HKEY {
        match self {
            Hive::User => HKEY_CURRENT_USER,
            Hive::Machine => HKEY_LOCAL_MACHINE,
            Hive::Accounts => HKEY_USERS,
        }
    }
}

/// A value's type and bytes, as the registry has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    kind: REG_VALUE_TYPE,
    data: Vec<u8>,
}

impl Value {
    pub fn binary(bytes: &[u8]) -> Self {
        Self {
            kind: REG_BINARY,
            data: bytes.to_vec(),
        }
    }
    pub fn as_binary(&self) -> Option<&[u8]> {
        (self.kind == REG_BINARY).then_some(self.data.as_slice())
    }
    /// Preserve the type when checking the identity of a startup command.
    pub fn command(&self) -> Option<(String, bool)> {
        if !matches!(self.kind, REG_SZ | REG_EXPAND_SZ) {
            return None;
        }
        let text = self.to_text();
        if text.is_empty() || Self::text(&text).data != self.data {
            return None;
        }
        Some((text, self.kind == REG_EXPAND_SZ))
    }
    pub fn dword(number: u32) -> Self {
        Self {
            kind: REG_DWORD,
            data: number.to_le_bytes().to_vec(),
        }
    }

    pub fn as_dword(&self) -> Option<u32> {
        if self.kind != REG_DWORD {
            return None;
        }
        Some(u32::from_le_bytes(self.data.as_slice().try_into().ok()?))
    }

    pub fn text(text: &str) -> Self {
        let units = text.encode_utf16().chain([0]);
        Self {
            kind: REG_SZ,
            data: units.flat_map(u16::to_le_bytes).collect(),
        }
    }

    /// Its text, up to the first zero.
    pub fn to_text(&self) -> String {
        let units = self.data.as_chunks::<2>().0.iter();
        let units = units.map(|unit| u16::from_le_bytes(*unit));
        let text: Vec<u16> = units.take_while(|unit| *unit != 0).collect();
        String::from_utf16_lossy(&text)
    }

    /// Whether it is text with nothing in it.
    pub fn is_blank(&self) -> bool {
        self.to_text().trim().is_empty()
    }
}

/// An open key, closed when dropped.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key is owned here and closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn missing(code: WIN32_ERROR) -> bool {
    code == ERROR_FILE_NOT_FOUND || code == ERROR_PATH_NOT_FOUND
}

/// The key at `path`; `None` when there is none.
fn open(hive: Hive, path: &str, access: REG_SAM_FLAGS) -> Result<Option<Key>> {
    let mut key = HKEY::default();
    // SAFETY: the path outlives the call; `key` is written only on success.
    let code = unsafe { RegOpenKeyExW(hive.root(), &HSTRING::from(path), None, access, &mut key) };
    if missing(code) {
        return Ok(None);
    }
    code.ok()
        .with_context(|| format!(r"open {hive:?}\{path}"))?;
    Ok(Some(Key(key)))
}

fn create(
    hive: Hive,
    path: &str,
    options: REG_OPEN_CREATE_OPTIONS,
    access: REG_SAM_FLAGS,
) -> Result<Key> {
    let mut key = HKEY::default();
    // SAFETY: the path outlives the call; `key` is written only on success.
    unsafe {
        RegCreateKeyExW(
            hive.root(),
            &HSTRING::from(path),
            None,
            PCWSTR::null(),
            options,
            access,
            None,
            &mut key,
            None,
        )
    }
    .ok()
    .with_context(|| format!(r"open {hive:?}\{path} to write"))?;
    Ok(Key(key))
}

/// Keep the shell registration, permissions and data intact under a
/// different leaf. Never merge or overwrite an existing destination.
pub fn rename(hive: Hive, parent: &str, from: &str, to: &str) -> Result<()> {
    use windows::Win32::System::Registry::{KEY_WRITE, RegRenameKey};
    ensure!(
        !from.contains('\\') && !to.contains('\\'),
        "expected leaf names"
    );
    let key = open(hive, parent, KEY_WRITE)?.context("missing parent key")?;
    // SAFETY: both terminated leaf names and the open parent outlive the call.
    unsafe { RegRenameKey(key.0, &HSTRING::from(from), &HSTRING::from(to)) }.ok()?;
    Ok(())
}

pub fn names(hive: Hive, path: &str) -> Result<Vec<String>> {
    let Some(key) = open(hive, path, KEY_QUERY_VALUE)? else {
        return Ok(Vec::new());
    };
    let mut result = Vec::new();
    // 16,383 UTF-16 units plus a terminating NUL.
    let mut name = vec![0u16; 16384];
    for index in 0..=4096 {
        let mut len = name.len() as u32;
        // SAFETY: the buffer has len writable units. This call requests no data.
        let code = unsafe {
            RegEnumValueW(
                key.0,
                index,
                Some(PWSTR(name.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            )
        };
        if code == ERROR_NO_MORE_ITEMS {
            return Ok(result);
        }
        code.ok()?;
        result.push(String::from_utf16(&name[..len as usize])?);
    }
    anyhow::bail!("unexpected number of registry entries")
}

pub fn key_exists(hive: Hive, path: &str) -> Result<bool> {
    Ok(open(hive, path, KEY_READ)?.is_some())
}

/// The value `name` of the key at `path`, the key's default one when `name`
/// is empty; `None` without the value or the key.
pub fn read(hive: Hive, path: &str, name: &str) -> Result<Option<Value>> {
    let Some(key) = open(hive, path, KEY_READ)? else {
        return Ok(None);
    };
    let name = HSTRING::from(name);
    let mut data = vec![0; 512];
    loop {
        let (mut kind, mut length) = (REG_VALUE_TYPE::default(), data.len() as u32);
        // SAFETY: `length` is the buffer's own size, and all of it outlives
        // the call.
        let code = unsafe {
            RegQueryValueExW(
                key.0,
                &name,
                None,
                Some(&mut kind),
                Some(data.as_mut_ptr()),
                Some(&mut length),
            )
        };
        if missing(code) {
            return Ok(None);
        }
        // Longer than the buffer, or grown since it was sized.
        if code == ERROR_MORE_DATA {
            data.resize((length as usize).max(data.len() * 2), 0);
            continue;
        }
        code.ok()
            .with_context(|| format!(r"read {hive:?}\{path}"))?;
        data.truncate(length as usize);
        return Ok(Some(Value { kind, data }));
    }
}

fn set(key: &Key, name: &str, value: &Value) -> Result<()> {
    // SAFETY: the name and the bytes outlive the call.
    unsafe {
        RegSetValueExW(
            key.0,
            &HSTRING::from(name),
            None,
            value.kind,
            Some(&value.data),
        )
    }
    .ok()?;
    Ok(())
}

/// Writes a value, making the key if there is none.
pub fn write(hive: Hive, path: &str, name: &str, value: &Value) -> Result<()> {
    let key = create(hive, path, REG_OPTION_NON_VOLATILE, KEY_SET_VALUE)?;
    set(&key, name, value).with_context(|| format!(r"write {hive:?}\{path}"))
}

/// Writes a value of a machine key that administrators may only read, by the
/// rights they have to restore backups: the key's owner and permissions stay
/// as they are. The key must be there already.
pub fn write_protected(path: &str, name: &str, value: &Value) -> Result<()> {
    ensure!(
        key_exists(Hive::Machine, path)?,
        r"there is no Machine\{path}"
    );
    with_privileges(&[SE_BACKUP_NAME, SE_RESTORE_NAME], || {
        let key = create(
            Hive::Machine,
            path,
            REG_OPTION_BACKUP_RESTORE,
            KEY_SET_VALUE,
        )?;
        set(&key, name, value).with_context(|| format!(r"write Machine\{path}"))
    })
}

/// Deletes a value, if it is there.
pub fn delete_value(hive: Hive, path: &str, name: &str) -> Result<()> {
    let Some(key) = open(hive, path, KEY_SET_VALUE)? else {
        return Ok(());
    };
    // SAFETY: the name outlives the call.
    let code = unsafe { RegDeleteValueW(key.0, &HSTRING::from(name)) };
    if missing(code) {
        return Ok(());
    }
    code.ok()
        .with_context(|| format!(r"delete a value of {hive:?}\{path}"))
}

/// Deletes a key and its values, if it is there; fails on one with subkeys.
pub fn delete_key(hive: Hive, path: &str) -> Result<()> {
    // SAFETY: the path outlives the call.
    let code = unsafe { RegDeleteKeyW(hive.root(), &HSTRING::from(path)) };
    if missing(code) {
        return Ok(());
    }
    code.ok()
        .with_context(|| format!(r"delete {hive:?}\{path}"))
}

/// Deletes a key that holds nothing, and leaves any other alone.
pub fn delete_key_if_empty(hive: Hive, path: &str) -> Result<()> {
    let Some(key) = open(hive, path, KEY_QUERY_VALUE)? else {
        return Ok(());
    };
    let (mut subkeys, mut values) = (0, 0);
    // SAFETY: the pointers are to locals that outlive the call.
    unsafe {
        RegQueryInfoKeyW(
            key.0,
            None,
            None,
            None,
            Some(&mut subkeys),
            None,
            None,
            Some(&mut values),
            None,
            None,
            None,
            None,
        )
    }
    .ok()
    .with_context(|| format!(r"look into {hive:?}\{path}"))?;
    drop(key);
    if subkeys == 0 && values == 0 {
        delete_key(hive, path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Registry::REG_EXPAND_SZ;

    use super::*;

    /// A key of this test's own under the user's hive, gone afterwards.
    struct Scratch(String);

    impl Scratch {
        fn new(name: &str) -> Self {
            Self(format!(r"Software\SillTest\{name}-{}", std::process::id()))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = delete_key(Hive::User, &self.0);
            let _ = delete_key_if_empty(Hive::User, r"Software\SillTest");
        }
    }

    #[test]
    fn a_value_comes_back_with_its_type_and_bytes() {
        let key = Scratch::new("value");
        assert!(!key_exists(Hive::User, &key.0).unwrap());
        assert_eq!(read(Hive::User, &key.0, "").unwrap(), None);
        let long = Value {
            kind: REG_EXPAND_SZ,
            ..Value::text(&r"%SystemRoot%\".repeat(100))
        };
        write(Hive::User, &key.0, "", &long).unwrap();
        assert_eq!(read(Hive::User, &key.0, "").unwrap(), Some(long));
        assert_eq!(read(Hive::User, &key.0, "other").unwrap(), None);
        delete_value(Hive::User, &key.0, "").unwrap();
        assert_eq!(read(Hive::User, &key.0, "").unwrap(), None);
        assert!(key_exists(Hive::User, &key.0).unwrap());
    }

    #[test]
    fn only_an_empty_key_is_deleted_as_empty() {
        let key = Scratch::new("empty");
        write(Hive::User, &key.0, "kept", &Value::text("x")).unwrap();
        delete_key_if_empty(Hive::User, &key.0).unwrap();
        assert!(key_exists(Hive::User, &key.0).unwrap());
        delete_value(Hive::User, &key.0, "kept").unwrap();
        delete_key_if_empty(Hive::User, &key.0).unwrap();
        assert!(!key_exists(Hive::User, &key.0).unwrap());
    }

    #[test]
    fn blank_text_is_nothing_or_spaces() {
        assert!(Value::text("").is_blank());
        assert!(Value::text("  ").is_blank());
        assert!(!Value::text("a.dll").is_blank());
        assert_eq!(Value::text(r"C:\窗.dll").to_text(), r"C:\窗.dll");
    }
}
