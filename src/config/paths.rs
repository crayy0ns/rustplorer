use crate::error::Result;
use directories::{ProjectDirs, UserDirs};
use std::path::PathBuf;

/// Cross-platform filesystem paths used by Rustplorer.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub config_file: PathBuf,
    pub database_file: PathBuf,
    pub profiles_dir: PathBuf,
    pub default_profile_dir: PathBuf,
    pub containers_dir: PathBuf,
    pub filters_dir: PathBuf,
    pub chrome_dir: PathBuf,
    pub user_chrome_css: PathBuf,
    pub user_content_css: PathBuf,
    pub default_downloads_dir: PathBuf,
    pub extensions_dir: PathBuf,
}

impl AppPaths {
    /// Resolves standard OS-appropriate application directories with safe fallbacks.
    pub fn resolve() -> Self {
        let project = ProjectDirs::from("org", "rustplorer", "Rustplorer");
        let (config_dir, data_dir) = match project {
            Some(dirs) => (
                dirs.config_dir().to_path_buf(),
                dirs.data_local_dir().to_path_buf(),
            ),
            None => {
                let home = UserDirs::new()
                    .map(|u| u.home_dir().to_path_buf())
                    .unwrap_or_else(|| PathBuf::from("."));
                let base = home.join(".rustplorer");
                (base.clone(), base)
            }
        };

        let default_downloads_dir = UserDirs::new()
            .and_then(|u| u.download_dir().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| data_dir.join("Downloads"));

        let config_file = config_dir.join("config.toml");
        let database_file = data_dir.join("rustplorer.db");
        let profiles_dir = data_dir.join("profiles");
        let default_profile_dir = profiles_dir.join("default");
        let containers_dir = profiles_dir.join("containers");
        let filters_dir = config_dir.join("filters");
        let chrome_dir = config_dir.join("chrome");
        let user_chrome_css = chrome_dir.join("userChrome.css");
        let user_content_css = chrome_dir.join("userContent.css");
        let extensions_dir = data_dir.join("extensions");

        Self {
            config_dir,
            data_dir,
            config_file,
            database_file,
            profiles_dir,
            default_profile_dir,
            containers_dir,
            filters_dir,
            chrome_dir,
            user_chrome_css,
            user_content_css,
            default_downloads_dir,
            extensions_dir,
        }
    }

    /// Creates all required application directories if they do not exist.
    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            &self.config_dir,
            &self.data_dir,
            &self.profiles_dir,
            &self.default_profile_dir,
            &self.containers_dir,
            &self.filters_dir,
            &self.chrome_dir,
            &self.default_downloads_dir,
            &self.extensions_dir,
        ] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// Returns the isolated data directory for a container group ID.
    pub fn container_profile_dir(&self, group_id: &str) -> PathBuf {
        let sanitized: String = group_id
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.containers_dir.join(sanitized)
    }

    /// Reads optional userChrome.css if present.
    pub fn read_user_chrome_css(&self) -> String {
        std::fs::read_to_string(&self.user_chrome_css).unwrap_or_default()
    }

    /// Reads optional userContent.css if present.
    pub fn read_user_content_css(&self) -> String {
        std::fs::read_to_string(&self.user_content_css).unwrap_or_default()
    }
}
