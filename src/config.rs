use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use windows::core::{Error, Result, HRESULT};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ScalingMode {
    #[default]
    Fill,
    Fit,
    Stretch,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Config {
    pub video_path: String,
    pub muted: bool,
    pub volume: f64,
    pub scaling: ScalingMode,
    pub pause_on_fullscreen: bool,
    pub pause_on_maximized: bool,
    pub pause_on_battery: bool,
    pub start_with_windows: bool,
    pub shell_verb_enabled: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            video_path: String::new(),
            muted: true,
            volume: 0.5,
            scaling: ScalingMode::Fill,
            pause_on_fullscreen: true,
            pause_on_maximized: false,
            pause_on_battery: false,
            start_with_windows: false,
            shell_verb_enabled: false,
        }
    }
}

pub fn config_directory() -> Result<PathBuf> {
    let app_data = std::env::var_os("APPDATA")
        .ok_or_else(|| Error::new(HRESULT(0x80070003_u32 as i32), "APPDATA is not available"))?;
    Ok(PathBuf::from(app_data).join("NativeVideoWallpaper"))
}

pub fn config_path() -> Result<PathBuf> {
    Ok(config_directory()?.join("config.json"))
}

pub fn load() -> Result<Config> {
    let path = config_path()?;
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(error) => {
            return Err(Error::new(
                HRESULT(0x80070005_u32 as i32),
                format!("Could not read configuration: {error}"),
            ))
        }
    };

    let config: Config = serde_json::from_str(&text).map_err(|error| {
        Error::new(
            HRESULT(0x8007000d_u32 as i32),
            format!("Configuration JSON is invalid: {error}"),
        )
    })?;
    if !config.volume.is_finite() || !(0.0..=1.0).contains(&config.volume) {
        return Err(Error::new(
            HRESULT(0x8007000d_u32 as i32),
            "Configuration volume must be between 0 and 1",
        ));
    }
    Ok(config)
}

pub fn save(config: &Config) -> Result<()> {
    let directory = config_directory()?;
    fs::create_dir_all(&directory).map_err(|error| {
        Error::new(
            HRESULT(0x80070005_u32 as i32),
            format!("Could not create configuration directory: {error}"),
        )
    })?;

    let json = serde_json::to_vec_pretty(config)
        .map_err(|error| Error::new(HRESULT(0x80004005_u32 as i32), error.to_string()))?;
    let path = directory.join("config.json");
    let temporary = directory.join("config.json.tmp");
    fs::write(&temporary, json).map_err(|error| {
        Error::new(
            HRESULT(0x80070005_u32 as i32),
            format!("Could not write configuration: {error}"),
        )
    })?;

    let path_wide = path
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let temporary_wide = temporary
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect::<Vec<_>>();
    let result = unsafe {
        windows::Win32::Storage::FileSystem::MoveFileExW(
            windows::core::PCWSTR::from_raw(temporary_wide.as_ptr()),
            windows::core::PCWSTR::from_raw(path_wide.as_ptr()),
            windows::Win32::Storage::FileSystem::MOVEFILE_REPLACE_EXISTING
                | windows::Win32::Storage::FileSystem::MOVEFILE_WRITE_THROUGH,
        )
    };
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

pub fn log(message: &str) {
    let Ok(directory) = config_directory() else {
        return;
    };
    if fs::create_dir_all(&directory).is_err() {
        return;
    }
    let path = directory.join("app.log");
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        use std::io::Write;
        let _ = writeln!(
            file,
            "[{}] {}",
            chrono_like_timestamp(),
            message.replace('\r', " ").replace('\n', " ")
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Config, ScalingMode};

    #[test]
    fn missing_settings_use_safe_defaults() {
        let config: Config = serde_json::from_str(r#"{"video_path":"C:\\wallpaper.mp4"}"#).unwrap();
        assert_eq!(config.video_path, "C:\\wallpaper.mp4");
        assert!(config.muted);
        assert_eq!(config.volume, 0.5);
        assert_eq!(config.scaling, ScalingMode::Fill);
        assert!(config.pause_on_fullscreen);
        assert!(!config.pause_on_maximized);
        assert!(!config.pause_on_battery);
    }

    #[test]
    fn scaling_mode_serializes_as_snake_case() {
        assert_eq!(
            serde_json::to_string(&ScalingMode::Stretch).unwrap(),
            "\"stretch\""
        );
    }
}

fn chrono_like_timestamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    format!("unix:{seconds}")
}

use std::os::windows::ffi::OsStrExt;
