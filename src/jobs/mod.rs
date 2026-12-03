//! Background jobs and admin commands: `magnustools_rs <command>`. On
//! Toolforge, the jobs framework runs them (see `jobs.yaml`).

mod dashboard_alerts;
mod mail;
mod monitor;

use crate::buggregator::dashboard::{self, admin, maintenance};
use crate::buggregator::{dedupe, issues, update};
use crate::state::AppState;
use anyhow::{Result, bail};
use clap::Subcommand;

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Issues from talk pages, forges, Phabricator and the wishlist (hourly;
    /// Codeberg, Toolhub and the wishlist once a day; GitHub hourly with a token).
    BuggregatorUpdate {
        /// Run every source now, regardless of the hourly cadence.
        #[arg(long)]
        full: bool,
    },
    /// Only the tidying up of issues: dates, tools, closing old ones.
    BuggregatorMaintenance,
    /// Collapses duplicate issues, users, texts and links; dry run unless `--apply`.
    BuggregatorDedupe {
        #[arg(long)]
        apply: bool,
    },
    /// Tool descriptions and keywords from Toolhub.
    Toolhub,
    /// What each tool's web address answers (twice an hour).
    Webstatus,
    /// Service dashboard: end inference, rollups, retention (hourly).
    DashboardMaintenance,
    /// Mails services on the dashboard that are offline for over ten minutes (every five minutes).
    DashboardAlerts,
    /// Checks tools not on the dashboard, writes tool_status.html, mails new alerts (twice an hour).
    Monitor,
    /// Rebuilds one wiki's most-wanted list (`enwiki` or `enwiki_p`; daily).
    MostWanted { wiki: String },
    /// Rebuilds the Wikidata Terminator's candidate index (daily).
    TerminatorRefresh,
    /// Service dashboard administration.
    #[command(subcommand)]
    Dashboard(DashboardCommand),
    /// Sets the status of an issue (OPEN or CLOSED).
    IssueStatus { issue_id: u64, status: String },
}

#[derive(Debug, Subcommand)]
pub enum DashboardCommand {
    /// Registers a service and prints its token, which cannot be shown again.
    Add {
        name: String,
        label: Option<String>,
        url: Option<String>,
        tool_id: Option<u64>,
    },
    /// Prints a new token; the old one stops working at once.
    Rotate {
        name: String,
    },
    Enable {
        name: String,
    },
    Disable {
        name: String,
    },
    List,
    /// Re-classifies inferred ends, after the inference changed.
    Reinfer,
}

pub async fn run(command: Command, state: &AppState) -> Result<()> {
    let mut conn = state.tool_db.conn().await?;
    let now = dashboard::now();
    match command {
        Command::BuggregatorUpdate { full } => update::update(state, full).await?,
        Command::BuggregatorMaintenance => update::maintenance(&mut conn).await?,
        Command::BuggregatorDedupe { apply } => dedupe::run(&mut conn, apply).await?,
        Command::Toolhub => update::toolhub(state, &mut conn).await?,
        Command::Webstatus => update::web_status(&mut conn).await?,
        Command::DashboardMaintenance => maintenance::maintenance(&mut conn, now).await?,
        Command::DashboardAlerts => dashboard_alerts::run(state).await?,
        Command::Monitor => monitor::run(state).await?,
        Command::MostWanted { wiki } => crate::tools::most_wanted::update(state, &wiki).await?,
        Command::TerminatorRefresh => crate::tools::terminator::refresh(state).await?,
        Command::IssueStatus { issue_id, status } => {
            let status = status.to_uppercase();
            if !issues::STATUSES.contains(&status.as_str()) {
                bail!("'{status}' is not a valid issue status");
            }
            if !issues::issue_exists(&mut conn, issue_id).await? {
                bail!("No issue {issue_id}");
            }
            issues::set_status(&mut conn, issue_id, &status, crate::buggregator::MAINTAINER).await?;
        }
        Command::Dashboard(command) => match command {
            DashboardCommand::Add { name, label, url, tool_id } => {
                let label = label.unwrap_or_default();
                println!(
                    "{}",
                    admin::add_service(&mut conn, &name, &label, &url.unwrap_or_default(), tool_id, now).await?
                );
            }
            DashboardCommand::Rotate { name } => println!("{}", admin::rotate_token(&mut conn, &name).await?),
            DashboardCommand::Enable { name } => admin::set_active(&mut conn, &name, true).await?,
            DashboardCommand::Disable { name } => admin::set_active(&mut conn, &name, false).await?,
            DashboardCommand::List => {
                for (name, active, tool_id, label) in admin::list_services(&mut conn).await? {
                    let tool_id = tool_id.map_or_else(|| "-".to_string(), |id| id.to_string());
                    println!("{name:<24} {:<8} {tool_id:<8} {label}", if active { "active" } else { "inactive" });
                }
            }
            DashboardCommand::Reinfer => {
                for (uid, from, to) in maintenance::reinfer_ends(&mut conn).await? {
                    println!("{uid}: {from} => {to}");
                }
            }
        },
    }
    Ok(())
}
