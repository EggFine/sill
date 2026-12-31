//! Per-user application data. All writes fit into a single registry value.
//! Never read by an elevated step.
use crate::sys::registry::{self, Hive::User, Value};
use anyhow::{Result, ensure};
use serde::{Serialize, de::DeserializeOwned};
const KEY: &str = r"Software\Sill\Local";
const LIMIT: usize = 512 * 1024;
pub(crate) fn get<T: DeserializeOwned>(name: &str) -> Result<Option<T>> {
    let Some(raw) = registry::read(User, KEY, name)? else {
        return Ok(None);
    };
    let text = raw.to_text();
    ensure!(
        text.len() <= LIMIT && raw == Value::text(&text),
        "invalid Sill record"
    );
    Ok(Some(serde_json::from_str(&text)?))
}
pub(crate) fn put<T: Serialize + ?Sized>(name: &str, data: &T) -> Result<()> {
    let text = serde_json::to_string(data)?;
    ensure!(text.len() <= LIMIT, "Sill record is too large");
    let data = Value::text(&text);
    registry::write(User, KEY, name, &data)?;
    ensure!(
        registry::read(User, KEY, name)? == Some(data),
        "could not verify Sill record"
    );
    Ok(())
}

pub(crate) fn clear(name: &str) -> Result<()> {
    registry::delete_value(User, KEY, name)?;
    ensure!(
        registry::read(User, KEY, name)?.is_none(),
        "record still present"
    );
    Ok(())
}
