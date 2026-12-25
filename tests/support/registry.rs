//! A private HKCU key for testing application-owned and installer-owned strings.
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, REG_CREATED_NEW_KEY},
};

pub struct Registry {
    path: String,
    pub key: RegKey,
}

impl Registry {
    pub fn new() -> Result<Self> {
        let path = format!(r"Software\RsiRegistry{}", uuid::Uuid::new_v4().simple());
        let (key, result) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&path)?;
        ensure!(result == REG_CREATED_NEW_KEY);
        let fixture = Self { path, key };
        fixture.key.set_value("DisplayName", &"Overlay")?;
        Ok(fixture)
    }

    pub fn entries(&self) -> Value {
        json!([
            {"key":self.path,"name":"Build","value":"{version}"},
            {"key":self.path,"name":"DisplayName","value":"Overlay","preserve":false}
        ])
    }

    pub fn assert_values(&self, version: Option<&str>) -> Result<()> {
        assert_eq!(self.key.get_value::<String, _>("DisplayName")?, "Overlay");
        let build = self.key.get_value::<String, _>("Build");
        match version {
            Some(expected) => assert_eq!(build?, expected),
            None => assert_eq!(build.unwrap_err().kind(), std::io::ErrorKind::NotFound),
        }
        Ok(())
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey(&self.path);
    }
}
