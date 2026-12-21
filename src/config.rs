//! Typed configuration, loaded from a JSON file that is never committed.
//! See `config.json.template` for the shape.

use crate::tool_db::ToolDbConfig;
use anyhow::{Context, Result, bail};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use wikimisc::telemetry::TelemetryConfig;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The PHP tool's `public_html`, whose static files are served as they
    /// are: the libraries other tools load (`resources/`) and retired pages.
    /// The tools here need none of it. Relative paths, here and below, are
    /// relative to the config file.
    #[serde(default)]
    pub public_html: Option<PathBuf>,
    /// Database credentials (`replica.my.cnf`, as Toolforge provides it). With
    /// `local='true'` in it, connections go to SSH tunnels instead.
    #[serde(default = "default_replica_credentials")]
    pub replica_credentials: PathBuf,
    #[serde(default)]
    pub tool_db: ToolDbConfig,
    /// The Wikidata Terminator's candidate index, on ToolsDB.
    #[serde(default = "default_terminator_db")]
    pub terminator_db: ToolDbConfig,
    /// Where this service is reachable, for OAuth callbacks.
    #[serde(default = "default_public_url")]
    pub public_url: String,
    /// Encrypts the login cookies: 64 bytes, hex. Without one, a random key
    /// is used, so logins last only until a restart, and only on one replica.
    #[serde(default)]
    pub cookie_key: Option<SecretString>,
    /// OAuth consumers (`consumerKey`, `consumerSecret`, `agent`); without
    /// the file, logging in to that part is unavailable.
    #[serde(default = "default_buggregator_oauth")]
    pub buggregator_oauth: PathBuf,
    #[serde(default = "default_uploader_oauth")]
    pub uploader_oauth: PathBuf,
    /// The Flickr API key, alone in a file; without it, `flickrfree.php` is unavailable.
    #[serde(default)]
    pub flickr_key_file: Option<PathBuf>,
    /// Google Books API key. Without one, the legacy GData feed is used;
    /// the v1 API needs a key, as keyless requests hit the shared quota.
    #[serde(default)]
    pub google_books_api_key: Option<SecretString>,
    /// GitHub API token for the issue sync. Without one, GitHub's anonymous
    /// rate limit (60 requests/hour) applies. May also come from `$GITHUB_TOKEN`.
    #[serde(default)]
    pub github_token: Option<SecretString>,
    /// Cached Wikisource DNB word counts, written by the old dnbtools job.
    #[serde(default = "default_dnb_wordcount_file")]
    pub dnb_wordcount_file: PathBuf,
    /// The `most-wanted` lists, one `<wiki>_p.links.red` per wiki, written by
    /// the `most-wanted` job.
    #[serde(default = "default_most_wanted_dir")]
    pub most_wanted_dir: PathBuf,
    #[serde(default)]
    pub monitor: MonitorConfig,
    /// Service dashboard push; the token may also come from `$DASHBOARD_TOKEN`.
    #[serde(default)]
    pub telemetry: TelemetryConfig,
    /// Landlock sandbox mode: `off`, `best-effort` (default) or `require`.
    /// Overridden by `$MAGNUSTOOLS_SANDBOX`.
    #[serde(default)]
    pub sandbox: Option<String>,
}

/// The `monitor` job: checks tools, writes the status page, and mails new alerts.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonitorConfig {
    /// Without an address, alerts are only logged.
    #[serde(default)]
    pub mail_to: Option<String>,
    #[serde(default = "default_mail_from")]
    pub mail_from: String,
    #[serde(default = "default_smtp_host")]
    pub smtp_host: String,
    /// The last alert mail, so that an unchanged situation is mailed only once.
    #[serde(default = "default_monitor_state")]
    pub state_file: PathBuf,
    /// The dashboard services known to be offline, so that each outage is mailed only once.
    #[serde(default = "default_dashboard_state")]
    pub dashboard_state_file: PathBuf,
    /// The latest results, as a page; served as `/tool_status.html`.
    #[serde(default = "default_status_page")]
    pub status_page: PathBuf,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            mail_to: None,
            mail_from: default_mail_from(),
            smtp_host: default_smtp_host(),
            state_file: default_monitor_state(),
            dashboard_state_file: default_dashboard_state(),
            status_page: default_status_page(),
        }
    }
}

fn default_mail_from() -> String {
    "Tool monitor <tools.magnustools@toolforge.org>".to_string()
}

fn default_smtp_host() -> String {
    "mail.tools.wmcloud.org".to_string()
}

fn default_monitor_state() -> PathBuf {
    "monitor_last_message.html".into()
}

fn default_dashboard_state() -> PathBuf {
    "dashboard_alerts_state.txt".into()
}

fn default_status_page() -> PathBuf {
    "tool_status.html".into()
}

fn default_replica_credentials() -> PathBuf {
    "replica.my.cnf".into()
}

fn default_terminator_db() -> ToolDbConfig {
    ToolDbConfig { database: "{user}__terminator_p".to_string(), url: None }
}

fn default_public_url() -> String {
    "https://magnustools.toolforge.org".to_string()
}

fn default_buggregator_oauth() -> PathBuf {
    "buggregator_oauth.ini".into()
}

fn default_uploader_oauth() -> PathBuf {
    "oauth.ini".into()
}

fn default_dnb_wordcount_file() -> PathBuf {
    "/data/project/dnbtools/ws_dnb_wordcount.tab".into()
}

fn default_most_wanted_dir() -> PathBuf {
    "/data/project/magnustools/most_wanted".into()
}

impl Config {
    pub fn load(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("cannot read config file {}", path.display()))?;
        let mut config: Self =
            serde_json::from_str(&text).with_context(|| format!("invalid config file {}", path.display()))?;
        config.github_token = config
            .github_token
            .take()
            .map(|token| token.expose_secret().trim().to_string())
            .or_else(|| std::env::var("GITHUB_TOKEN").ok().map(|token| token.trim().to_string()))
            .filter(|token| !token.is_empty())
            .map(SecretString::from);
        // Used by concatenation (`{public_url}/buggregator/`), so keep it
        // without a trailing slash and reject anything that is not a URL.
        let public_url = url::Url::parse(&config.public_url)
            .with_context(|| format!("public_url is not a URL: {}", config.public_url))?;
        if !matches!(public_url.scheme(), "http" | "https") {
            bail!("public_url must be an http or https URL");
        }
        config.public_url = public_url.as_str().trim_end_matches('/').to_string();
        let dir = path.parent().unwrap_or(Path::new("."));
        config.public_html = config.public_html.map(|p| dir.join(p));
        config.flickr_key_file = config.flickr_key_file.map(|f| dir.join(f));
        config.dnb_wordcount_file = dir.join(&config.dnb_wordcount_file);
        config.most_wanted_dir = dir.join(&config.most_wanted_dir);
        config.replica_credentials = dir.join(&config.replica_credentials);
        config.buggregator_oauth = dir.join(&config.buggregator_oauth);
        config.uploader_oauth = dir.join(&config.uploader_oauth);
        config.monitor.state_file = dir.join(&config.monitor.state_file);
        config.monitor.dashboard_state_file = dir.join(&config.monitor.dashboard_state_file);
        config.monitor.status_page = dir.join(&config.monitor.status_page);
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Loads `json` as a config file; also returns the directory it was in.
    fn load(json: &str) -> (Result<Config>, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        std::fs::write(&path, json).unwrap();
        (Config::load(&path), dir)
    }

    #[test]
    fn relative_paths_are_relative_to_the_config_file() {
        let (config, dir) = load(r#"{"public_html": "php/public_html"}"#);
        let config = config.unwrap();
        assert_eq!(config.public_html, Some(dir.path().join("php/public_html")));
        assert_eq!(config.replica_credentials, dir.path().join("replica.my.cnf"));
        assert_eq!(config.dnb_wordcount_file, Path::new("/data/project/dnbtools/ws_dnb_wordcount.tab"));
        assert_eq!(config.most_wanted_dir, Path::new("/data/project/magnustools/most_wanted"));
        assert_eq!(config.monitor.status_page, dir.path().join("tool_status.html"));
        assert_eq!(config.terminator_db.database, "{user}__terminator_p");
        assert!(config.telemetry.token.is_none());
    }

    #[test]
    fn public_url_is_validated_and_normalised() {
        assert_eq!(load(r#"{"public_url": "https://example.org/"}"#).0.unwrap().public_url, "https://example.org");
        assert!(load(r#"{"public_url": "not a url"}"#).0.is_err());
        assert!(load(r#"{"public_url": "ftp://example.org"}"#).0.is_err());
    }

    #[test]
    fn github_token_is_optional() {
        let (config, _dir) = load(r#"{"github_token": "abc"}"#);
        assert_eq!(config.unwrap().github_token.unwrap().expose_secret(), "abc");
    }

    #[test]
    fn terminator_db_is_configurable() {
        let (config, _dir) = load(r#"{"terminator_db": {"database": "x__y"}}"#);
        assert_eq!(config.unwrap().terminator_db.database, "x__y");
    }

    #[test]
    fn absolute_paths_stay() {
        let (config, _dir) = load(r#"{"public_html": "/data/project/x/public_html"}"#);
        assert_eq!(config.unwrap().public_html.as_deref(), Some(Path::new("/data/project/x/public_html")));
    }

    #[test]
    fn dnb_wordcount_file_is_configurable() {
        let (config, dir) = load(r#"{"dnb_wordcount_file": "dnb.tab"}"#);
        assert_eq!(config.unwrap().dnb_wordcount_file, dir.path().join("dnb.tab"));
    }

    #[test]
    fn most_wanted_dir_is_configurable() {
        let (config, dir) = load(r#"{"most_wanted_dir": "most_wanted"}"#);
        assert_eq!(config.unwrap().most_wanted_dir, dir.path().join("most_wanted"));
    }

    #[test]
    fn google_books_api_key_is_optional() {
        assert!(load("{}").0.unwrap().google_books_api_key.is_none());
        let (config, _dir) = load(r#"{"google_books_api_key": "key"}"#);
        assert_eq!(config.unwrap().google_books_api_key.unwrap().expose_secret(), "key");
    }

    #[test]
    fn secrets_are_redacted_in_debug() {
        let (config, _dir) = load(
            r#"{"cookie_key": "0123456789abcdef", "google_books_api_key": "book-key", "github_token": "gh-token"}"#,
        );
        let debug = format!("{:?}", config.unwrap());
        for secret in ["0123456789abcdef", "book-key", "gh-token"] {
            assert!(!debug.contains(secret), "{secret} leaked in {debug}");
        }
    }

    #[test]
    fn typos_are_errors_but_everything_has_a_default() {
        assert!(load(r#"{"public_html": "x", "telemtry": {}}"#).0.is_err());
        assert!(load("{}").0.unwrap().public_html.is_none());
    }
}
