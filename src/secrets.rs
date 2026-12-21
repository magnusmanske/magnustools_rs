//! Secrets read once at start-up, before the sandbox is applied. After this,
//! the files they came from need not remain readable.

use crate::config::Config;
use crate::oauth::Consumer;
use anyhow::{Context, Result};
use secrecy::SecretString;
use std::path::Path;
use wikimisc::toolforge::Credentials;

pub struct Secrets {
    /// The database credentials, shared by every pool.
    pub database: Credentials,
    pub buggregator_oauth: Option<Consumer>,
    pub uploader_oauth: Option<Consumer>,
    /// The Flickr API key, read from `flickr_key_file`.
    pub flickr_key: Option<SecretString>,
}

impl Secrets {
    /// Reads the database credentials, both OAuth consumers and the Flickr
    /// key. Missing OAuth files and a missing or unreadable Flickr key only
    /// disable their feature, as before.
    pub fn load(config: &Config) -> Result<Self> {
        let database = Credentials::from_my_cnf(&config.replica_credentials).with_context(|| {
            format!("cannot read the database credentials from {}", config.replica_credentials.display())
        })?;
        let buggregator_oauth = consumer(&config.buggregator_oauth);
        let uploader_oauth = consumer(&config.uploader_oauth);
        let flickr_key = config.flickr_key_file.as_ref().and_then(|path| match std::fs::read_to_string(path) {
            Ok(key) => {
                let key = key.trim();
                (!key.is_empty()).then(|| SecretString::from(key.to_string()))
            }
            Err(error) => {
                tracing::warn!("Flickr unavailable: cannot read {}: {error}", path.display());
                None
            }
        });
        Ok(Self { database, buggregator_oauth, uploader_oauth, flickr_key })
    }
}

fn consumer(path: &Path) -> Option<Consumer> {
    match Consumer::from_ini(path) {
        Ok(consumer) => Some(consumer),
        Err(error) => {
            tracing::warn!("OAuth unavailable: {error:#}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use secrecy::ExposeSecret;

    #[test]
    fn loads_everything_once() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::write(root.join("replica.my.cnf"), "[client]\nuser='u12345'\npassword='s3cret'\n").unwrap();
        for ini in ["buggregator_oauth.ini", "oauth.ini"] {
            std::fs::write(
                root.join(ini),
                "consumerKey=key\nconsumerSecret=secret\nagent=Agent/1.0 ground@example.org\n",
            )
            .unwrap();
        }
        std::fs::write(root.join("flickr_key.txt"), "flickr-key\n").unwrap();
        let config_path = root.join("config.json");
        std::fs::write(&config_path, r#"{"flickr_key_file": "flickr_key.txt"}"#).unwrap();
        let config = Config::load(&config_path).unwrap();
        let secrets = Secrets::load(&config).unwrap();
        assert_eq!(secrets.database.user(), "u12345");
        assert_eq!(secrets.buggregator_oauth.unwrap().key(), "key");
        assert_eq!(secrets.uploader_oauth.unwrap().secret(), "secret");
        assert_eq!(secrets.flickr_key.unwrap().expose_secret(), "flickr-key");
    }

    #[test]
    fn command_line_secrets_are_required() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.json");
        std::fs::write(&config_path, "{}").unwrap();
        let config = Config::load(&config_path).unwrap();
        assert!(Secrets::load(&config).is_err());
    }
}
