//! The sandbox policy for the web service and each job command: which paths
//! and TCP ports the process may use after start-up. The policy itself is
//! plain data so it can be unit-tested here, on any platform; the Linux-only
//! Landlock application lives in `wikimisc::sandbox`.

use crate::config::Config;
use crate::jobs::Command;
use std::path::Path;
use wikimisc::sandbox::{Policy, SandboxStatus};

const DNS: u16 = 53;
const HTTP: u16 = 80;
const HTTPS: u16 = 443;
const MYSQL: u16 = 3306;
const SMTP: u16 = 25;

/// Builds the policy for a command, or for the web service when `command` is
/// `None`. Missing paths are skipped by the policy helpers.
pub fn policy(config: &Config, command: Option<&Command>, port: u16) -> Policy {
    let mut policy = Policy::system();
    match command {
        None => {
            if let Some(path) = &config.public_html {
                policy.add_read_only(path);
            }
            policy.add_read_only(&config.dnb_wordcount_file);
            policy.add_read_only(&config.most_wanted_dir);
            policy.add_read_only(&config.monitor.status_page);
            // The OAuth uploader downloads into temporary files.
            policy.add_read_write(std::env::temp_dir());
            policy.connect_tcp.extend([DNS, HTTP, HTTPS, MYSQL]);
            policy.bind_tcp.insert(port);
        }
        Some(Command::Monitor) => {
            policy.add_read_write(&config.monitor.status_page);
            policy.add_read_write(&config.monitor.state_file);
            policy.connect_tcp.extend([SMTP, DNS, HTTP, HTTPS, MYSQL]);
        }
        Some(Command::DashboardAlerts) => {
            policy.add_read_write(&config.monitor.dashboard_state_file);
            policy.connect_tcp.extend([SMTP, DNS, MYSQL]);
        }
        Some(Command::MostWanted { .. }) => {
            policy.add_read_write(&config.most_wanted_dir);
            policy.connect_tcp.extend([DNS, MYSQL]);
        }
        Some(_) => {
            policy.connect_tcp.extend([DNS, HTTP, HTTPS, MYSQL]);
        }
    }
    policy
}

/// Creates single-file state files empty if they do not exist yet, before the
/// sandbox is applied. A Landlock rule on a file binds to its inode, so a file
/// created after the restriction cannot be granted; the jobs then keep
/// rewriting these in place.
pub fn prepare_state_files(config: &Config, command: Option<&Command>) {
    let paths: Vec<&Path> = match command {
        None => vec![&config.monitor.status_page],
        Some(Command::Monitor) => vec![&config.monitor.status_page, &config.monitor.state_file],
        Some(Command::DashboardAlerts) => vec![&config.monitor.dashboard_state_file],
        Some(_) => vec![],
    };
    for path in paths {
        ensure_file(path);
    }
}

fn ensure_file(path: &Path) {
    if path.exists() {
        return;
    }
    match std::fs::OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(_) => tracing::info!("created {} for the sandbox", path.display()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(error) => tracing::warn!("cannot create {} before sandboxing: {error}", path.display()),
    }
}

/// Reports the sandbox status to telemetry as `magnustools_sandbox_enforced`
/// (0 off/not enforced, 1 partial, 2 fully) and `magnustools_sandbox_abi`.
pub fn report_telemetry(status: SandboxStatus, abi: u8) {
    let level = match status {
        SandboxStatus::NotEnforced => 0.0,
        SandboxStatus::PartiallyEnforced => 1.0,
        SandboxStatus::FullyEnforced => 2.0,
    };
    wikimisc::metrics::gauge!("magnustools_sandbox_enforced").set(level);
    wikimisc::metrics::gauge!("magnustools_sandbox_abi").set(f64::from(abi));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::DashboardCommand;

    struct Fixture {
        config: Config,
        _dir: tempfile::TempDir,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for file in [
            "public_html/index.html",
            "dnb.tab",
            "most_wanted/enwiki_p.links.red",
            "status.html",
            "state",
            "dashboard_state",
            "config.json",
        ] {
            let path = root.join(file);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(path, "").unwrap();
        }
        std::fs::create_dir_all(root.join("most_wanted")).unwrap();
        // Never granted by any policy.
        for secret in ["replica.my.cnf", "buggregator_oauth.ini", "oauth.ini", "flickr_key.txt"] {
            std::fs::write(root.join(secret), "").unwrap();
        }
        let path = root.join("config.json");
        std::fs::write(
            &path,
            r#"{
                "public_html": "public_html",
                "replica_credentials": "replica.my.cnf",
                "dnb_wordcount_file": "dnb.tab",
                "most_wanted_dir": "most_wanted",
                "flickr_key_file": "flickr_key.txt",
                "buggregator_oauth": "buggregator_oauth.ini",
                "uploader_oauth": "oauth.ini",
                "cookie_key": "0123456789abcdef",
                "monitor": {
                    "status_page": "status.html",
                    "state_file": "state",
                    "dashboard_state_file": "dashboard_state"
                }
            }"#,
        )
        .unwrap();
        Fixture { config: Config::load(&path).unwrap(), _dir: dir }
    }

    fn canonical(path: &Path) -> std::path::PathBuf {
        path.canonicalize().unwrap()
    }

    fn contains(paths: &[std::path::PathBuf], path: &Path) -> bool {
        paths.iter().any(|p| *p == canonical(path))
    }

    #[test]
    fn web_service_gets_read_only_data_temp_writes_and_its_port() {
        let fixture = fixture();
        let policy = policy(&fixture.config, None, 8123);
        let config = &fixture.config;
        assert!(contains(&policy.read_only, config.public_html.as_ref().unwrap()));
        assert!(contains(&policy.read_only, &config.dnb_wordcount_file));
        assert!(contains(&policy.read_only, &config.most_wanted_dir));
        assert!(contains(&policy.read_only, &config.monitor.status_page));
        assert!(policy.read_write.contains(&std::env::temp_dir().canonicalize().unwrap()));
        assert_eq!(policy.connect_tcp, [53, 80, 443, 3306].into_iter().collect());
        assert_eq!(policy.bind_tcp, [8123].into_iter().collect());
    }

    #[test]
    fn monitor_may_write_its_state_and_send_mail() {
        let fixture = fixture();
        let policy = policy(&fixture.config, Some(&Command::Monitor), 8000);
        assert!(contains(&policy.read_write, &fixture.config.monitor.status_page));
        assert!(contains(&policy.read_write, &fixture.config.monitor.state_file));
        assert!(!contains(&policy.read_write, &fixture.config.monitor.dashboard_state_file));
        assert_eq!(policy.connect_tcp, [25, 53, 80, 443, 3306].into_iter().collect());
        assert!(policy.bind_tcp.is_empty());
    }

    #[test]
    fn dashboard_alerts_may_write_only_the_dashboard_state() {
        let fixture = fixture();
        let policy = policy(&fixture.config, Some(&Command::DashboardAlerts), 8000);
        assert!(contains(&policy.read_write, &fixture.config.monitor.dashboard_state_file));
        assert_eq!(policy.read_write.len(), 1);
        assert_eq!(policy.connect_tcp, [25, 53, 3306].into_iter().collect());
        assert!(policy.bind_tcp.is_empty());
    }

    #[test]
    fn most_wanted_may_write_only_its_directory() {
        let fixture = fixture();
        let command = Command::MostWanted { wiki: "enwiki".into() };
        let policy = policy(&fixture.config, Some(&command), 8000);
        assert!(contains(&policy.read_write, &fixture.config.most_wanted_dir));
        assert_eq!(policy.read_write.len(), 1);
        assert_eq!(policy.connect_tcp, [53, 3306].into_iter().collect());
        assert!(policy.bind_tcp.is_empty());
    }

    #[test]
    fn other_jobs_cannot_write_or_bind() {
        let fixture = fixture();
        let commands = [
            Command::BuggregatorUpdate { full: false },
            Command::BuggregatorMaintenance,
            Command::Toolhub,
            Command::Webstatus,
            Command::DashboardMaintenance,
            Command::TerminatorRefresh,
            Command::IssueStatus { issue_id: 1, status: crate::jobs::IssueStatus::Open },
            Command::Dashboard(DashboardCommand::List),
        ];
        for command in &commands {
            let policy = policy(&fixture.config, Some(command), 8000);
            assert!(policy.read_write.is_empty(), "{command:?}");
            assert!(policy.bind_tcp.is_empty(), "{command:?}");
            assert_eq!(policy.connect_tcp, [53, 80, 443, 3306].into_iter().collect(), "{command:?}");
        }
    }

    #[test]
    fn credentials_and_config_are_never_granted() {
        let fixture = fixture();
        let config = &fixture.config;
        let sensitive = [
            config.replica_credentials.clone(),
            config.buggregator_oauth.clone(),
            config.uploader_oauth.clone(),
            config.flickr_key_file.clone().unwrap(),
        ];
        let commands = [
            None,
            Some(Command::Monitor),
            Some(Command::DashboardAlerts),
            Some(Command::MostWanted { wiki: "enwiki".into() }),
            Some(Command::Toolhub),
            Some(Command::Dashboard(DashboardCommand::List)),
        ];
        for command in &commands {
            let policy = policy(config, command.as_ref(), 8000);
            for path in &sensitive {
                assert!(!contains(&policy.read_only, path), "{command:?} granted {}", path.display());
                assert!(!contains(&policy.read_write, path), "{command:?} granted {}", path.display());
            }
            assert!(!policy.read_only.iter().any(|p| p.ends_with("environ")));
            assert!(!policy.read_only.iter().any(|p| p.ends_with("config.json")));
        }
    }

    #[test]
    fn missing_paths_are_skipped() {
        let fixture = fixture();
        let mut config = fixture.config.clone();
        config.public_html = Some(fixture._dir.path().join("does-not-exist"));
        let policy = policy(&config, None, 8000);
        assert!(!policy.read_only.iter().any(|p| p.ends_with("does-not-exist")));
    }

    #[test]
    fn state_files_are_created_before_the_sandbox() {
        let dir = tempfile::tempdir().unwrap();
        let config_path = dir.path().join("config.json");
        std::fs::write(&config_path, "{}").unwrap();
        let config = Config::load(&config_path).unwrap();
        assert!(!config.monitor.status_page.exists());
        prepare_state_files(&config, Some(&Command::Monitor));
        assert!(config.monitor.status_page.exists());
        assert!(config.monitor.state_file.exists());
        assert!(!config.monitor.dashboard_state_file.exists());
        prepare_state_files(&config, Some(&Command::DashboardAlerts));
        assert!(config.monitor.dashboard_state_file.exists());
    }
}
