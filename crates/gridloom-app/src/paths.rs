//! Platform app-data directory resolution and database initialization.
//!
//! The desktop identifier stays `com.gridloom.desktop` and the Linux directory
//! stays at the legacy Tauri-compatible location (`$XDG_DATA_HOME` or
//! `~/.local/share` + identifier) so existing local projects remain visible.
//! Mobile hosts must resolve their sandboxed app-private directory and call
//! [`initialize_state`] with it.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use gridloom_core::persistence::{Database, PersistenceError};

use crate::service::AppState;

/// Stable application identifier used for platform data directories.
pub const APP_IDENTIFIER: &str = "com.gridloom.desktop";
/// Local SQLite database filename inside the app data directory.
pub const DATABASE_FILE_NAME: &str = "gridloom.sqlite3";

/// Resolve the default per-user app data directory for the running desktop OS.
///
/// On Linux this preserves the legacy Tauri location so Phase 3–5 databases
/// remain available. `XDG_DATA_HOME` is used when it is an absolute path;
/// otherwise `$HOME/.local/share` is used.
pub fn default_data_dir() -> Result<PathBuf, String> {
    #[cfg(target_os = "linux")]
    {
        if let Some(xdg) = env::var_os("XDG_DATA_HOME") {
            let path = PathBuf::from(xdg);
            if !path.as_os_str().is_empty() && path.is_absolute() {
                return Ok(path.join(APP_IDENTIFIER));
            }
        }
        if let Some(home) = env::var_os("HOME") {
            let home = PathBuf::from(home);
            if home.is_absolute() {
                return Ok(home.join(".local/share").join(APP_IDENTIFIER));
            }
        }
        Err("The application data folder could not be located.".to_string())
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = env::var_os("HOME") {
            let home = PathBuf::from(home);
            if home.is_absolute() {
                return Ok(home
                    .join("Library/Application Support")
                    .join(APP_IDENTIFIER));
            }
        }
        Err("The application data folder could not be located.".to_string())
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = env::var_os("APPDATA") {
            let path = PathBuf::from(appdata);
            if !path.as_os_str().is_empty() && path.is_absolute() {
                return Ok(path.join(APP_IDENTIFIER));
            }
        }
        Err("The application data folder could not be located.".to_string())
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        Err("The application data folder is not supported on this platform.".to_string())
    }
}

/// Open or create the local database inside `data_dir`.
///
/// Creates the directory and makes a best-effort Unix permission restriction
/// (`0700` folder, `0600` database file). The database is not encrypted at
/// rest; failures to set permissions are intentionally non-fatal and disclosed
/// in Settings / Privacy.
pub fn initialize_state(data_dir: &Path) -> AppState {
    let database_path = data_dir.join(DATABASE_FILE_NAME);
    if data_dir.as_os_str().is_empty() {
        return AppState::new(
            database_path,
            Err("The application data folder could not be located.".to_string()),
        );
    }
    let database = match fs::create_dir_all(data_dir) {
        Ok(()) => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(data_dir, fs::Permissions::from_mode(0o700));
            }
            match Database::open(&database_path) {
                Ok(database) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = fs::set_permissions(
                            &database_path,
                            fs::Permissions::from_mode(0o600),
                        );
                    }
                    Ok(database)
                }
                Err(PersistenceError::UnsupportedSchema { .. }) => Err(
                    "The local database was created by a newer version of GridLoom and cannot be opened safely."
                        .to_string(),
                ),
                Err(_) => Err(
                    "The local database could not be opened. Check that the app data folder is writable, then restart GridLoom."
                        .to_string(),
                ),
            }
        }
        Err(_) => Err(
            "The app data folder could not be created. Check folder permissions, then restart GridLoom."
                .to_string(),
        ),
    };
    AppState::new(database_path, database)
}

/// Resolve the platform data directory and open the local database.
pub fn initialize_default() -> AppState {
    match default_data_dir() {
        Ok(dir) => initialize_state(&dir),
        Err(message) => AppState::new(PathBuf::new(), Err(message)),
    }
}
