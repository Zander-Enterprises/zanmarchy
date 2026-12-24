//! The app list in `apps.json`: six web apps to start with, and the owner's
//! changes to them.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::json;
use tauri::Url;

use super::address;
use super::config::{APPS, Files};
use super::error::{HubError, Item};
use crate::random::random_hex;

/// The longest name of an app, in characters.
pub(super) const MAX_NAME: usize = 64;

/// The design's icons. Any app may take any of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Icon {
    Notes,
    Mail,
    Git,
    Photos,
    Books,
    Passwords,
    Shelf,
    Globe,
    Drives,
    Server,
}

/// One app as the list has it. No `Debug`: its address is private.
#[derive(Serialize, Deserialize)]
pub struct App {
    /// Chosen by Rook. It will name the app's view and data folder.
    pub id: String,
    pub name: String,
    pub icon: Icon,
    /// As the owner typed it, and empty until then (`address::app`).
    #[serde(default)]
    pub address: String,
}

impl Files {
    /// The owner's app list, or the six apps with no address yet.
    pub fn apps(&self) -> Result<Vec<App>, HubError> {
        let Some(text) = self.read(APPS, Item::Apps)? else {
            return Ok(defaults());
        };
        let damaged = HubError::Damaged(Item::Apps);
        let apps: Vec<App> = serde_json::from_str(&text).map_err(|_| damaged)?;
        if !is_sound(&apps) {
            return Err(damaged);
        }
        Ok(apps)
    }

    /// Adds an app and returns its ID.
    pub fn add_app(&self, name: &str, icon: Icon, address: &str) -> Result<String, HubError> {
        let server = self.connection()?.server;
        let mut apps = self.apps()?;
        // Random, so a new app never gets a removed one's data folder.
        let random = random_hex::<8>().map_err(|e| HubError::Io(Item::Apps, e.kind()))?;
        let id = format!("app-{random}");
        apps.push(App {
            id: id.clone(),
            name: clean_name(name)?,
            icon,
            address: clean_address(address, &server)?,
        });
        self.save_apps(&apps)?;
        Ok(id)
    }

    /// Renames an app and, unless `address` is None, gives it that address.
    pub fn edit_app(&self, id: &str, name: &str, address: Option<&str>) -> Result<(), HubError> {
        let server = self.connection()?.server;
        let mut apps = self.apps()?;
        let app = apps
            .iter_mut()
            .find(|app| app.id == id)
            .ok_or(HubError::NoSuchApp)?;
        app.name = clean_name(name)?;
        if let Some(address) = address {
            app.address = clean_address(address, &server)?;
        }
        self.save_apps(&apps)
    }

    pub fn remove_app(&self, id: &str) -> Result<(), HubError> {
        let mut apps = self.apps()?;
        let before = apps.len();
        apps.retain(|app| app.id != id);
        if apps.len() == before {
            return Err(HubError::NoSuchApp);
        }
        self.save_apps(&apps)
    }

    fn save_apps(&self, apps: &[App]) -> Result<(), HubError> {
        // Indented, so the owner can edit it by hand.
        let text = format!("{:#}", json!(apps));
        self.write(APPS, Item::Apps, &text)
    }
}

fn clean_name(name: &str) -> Result<String, HubError> {
    let name = name.trim();
    let is_too_long = name.chars().count() > MAX_NAME;
    if name.is_empty() || is_too_long || name.contains(char::is_control) {
        return Err(HubError::BadName);
    }
    Ok(name.to_string())
}

/// An app's address as it is kept: none, or one that leads somewhere allowed.
fn clean_address(address: &str, server: &Url) -> Result<String, HubError> {
    let address = address.trim();
    if !address.is_empty() && address::app(address, server).is_none() {
        return Err(HubError::BadAddress);
    }
    Ok(address.to_string())
}

/// An ID names a view and a folder, so it is only letters, digits and dashes.
pub(super) fn is_id(id: &str) -> bool {
    let is_allowed = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    !id.is_empty() && id.len() <= MAX_NAME && id.bytes().all(is_allowed)
}

/// Whether every app has a name, and an ID of its own.
pub(super) fn is_sound(apps: &[App]) -> bool {
    let mut ids = HashSet::new();
    apps.iter()
        .all(|app| is_id(&app.id) && clean_name(&app.name).is_ok() && ids.insert(&app.id))
}

/// The six web apps. Drives and Server are Rook's own screens.
fn defaults() -> Vec<App> {
    let six = [
        ("Notes", Icon::Notes),
        ("Mail", Icon::Mail),
        ("Git", Icon::Git),
        ("Photos", Icon::Photos),
        ("Books", Icon::Books),
        ("Passwords", Icon::Passwords),
    ];
    six.into_iter()
        .map(|(name, icon)| App {
            id: name.to_ascii_lowercase(),
            name: name.to_string(),
            icon,
            address: String::new(),
        })
        .collect()
}
