//! Issues from Magnus' Wikimedia Phabricator tasks.
//!
//! Phabricator needs an API token for `maniphest.search`, so this reads the
//! public profile feed and task pages instead. The feed lists recent activity;
//! tasks found there and tasks already stored are fetched again each run, so
//! their status and title stay current.

use super::{NewIssue, ToolMatcher, create_issue, db_label, db_url, upsert_urls, upsert_users};
use crate::buggregator::issues::text_id;
use crate::buggregator::{MAINTAINER, issues};
use crate::regex;
use crate::state::AppState;
use anyhow::Result;
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;
use wikimisc::escape::unescape_html;
use wikimisc::mysql_async::Conn;
use wikimisc::mysql_async::prelude::Queryable;

const PROFILE: &str = "https://phabricator.wikimedia.org/p/magnusmanske/";
const TASK_URL: &str = "https://phabricator.wikimedia.org/T";
/// A description is a task's first remarkup block; comments can be long, so
/// cap one for the dashboard.
const MAX_DESCRIPTION: usize = 50_000;

static TASK_LINK: LazyLock<Regex> = LazyLock::new(|| regex(r#"href="/T(\d+)"#));
static TITLE: LazyLock<Regex> = LazyLock::new(|| regex(r"(?s)<title>(.*?)</title>"));
static HEADER: LazyLock<Regex> = LazyLock::new(|| regex(r"(?s)phui-header-subheader(.{0,2000})"));
/// The status tag wraps its icon in a nested `<span>`, so skip that before
/// capturing the visible status text (`Closed, Resolved`, `Open`, …).
static STATUS: LazyLock<Regex> =
    LazyLock::new(|| regex(r#"(?s)class="phui-tag-core[^"]*"[^>]*>\s*(?:<span[^>]*>.*?</span>)?(.*?)</span>"#));
static TIMESTAMP: LazyLock<Regex> = LazyLock::new(|| regex(r"(\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}) \(UTC\+0\)"));
static AUTHOR: LazyLock<Regex> = LazyLock::new(|| regex(r"(?s)Authored By(.{0,3000})"));
static PERSON: LazyLock<Regex> = LazyLock::new(|| regex(r#"phui-link-person"[^>]*>([^<]+)<"#));
static REMARKUP: LazyLock<Regex> = LazyLock::new(|| regex(r#"(?s)class="[^"]*remarkup[^"]*"[^>]*>(.*?)</div>"#));
static TAG: LazyLock<Regex> = LazyLock::new(|| regex(r"<[^>]*>"));

/// One task as the public page describes it.
#[derive(Debug)]
struct Task {
    url: String,
    label: String,
    status: &'static str,
    date_created: Option<String>,
    date_last: Option<String>,
    description: String,
    user: Option<String>,
}

pub(super) async fn from_phabricator(state: &AppState, conn: &mut Conn, tools: &ToolMatcher) -> Result<()> {
    let mut ids = recent_task_ids(state).await?;
    // Open tasks are tracked until they close; closed ones only reappear here
    // when the recent feed mentions them again.
    let stored: Vec<String> = conn.query("SELECT url FROM issue WHERE site='PHABRICATOR' AND status='OPEN'").await?;
    ids.extend(stored.iter().filter_map(|url| task_id(url)));
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        match fetch_task(state, id).await {
            Ok(Some(task)) => {
                let tool = tools.find_strict(&format!("{}\n{}", task.label, task.description));
                if let Err(e) = store_task(conn, &task, tool).await {
                    tracing::warn!("{}: {e:#}", task.url);
                }
            }
            Ok(None) => tracing::warn!("{}: task not found", format!("{TASK_URL}{id}")),
            Err(e) => tracing::warn!("{TASK_URL}{id}: {e:#}"),
        }
    }
    Ok(())
}

/// Task ids in the public profile's recent activity.
async fn recent_task_ids(state: &AppState) -> Result<Vec<u64>> {
    let html = state.http.get(PROFILE).send().await?.error_for_status()?.text().await?;
    let ids: HashSet<u64> = TASK_LINK.captures_iter(&html).filter_map(|c| c.get(1)?.as_str().parse().ok()).collect();
    Ok(ids.into_iter().collect())
}

/// The task id in a stored task URL.
fn task_id(url: &str) -> Option<u64> {
    url.rsplit_once("/T")?.1.parse().ok()
}

async fn fetch_task(state: &AppState, id: u64) -> Result<Option<Task>> {
    let url = format!("{TASK_URL}{id}");
    let response = state.http.get(&url).send().await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let html = response.error_for_status()?.text().await?;
    Ok(parse_task(&html, id))
}

/// `None` when the page has no title (not a task page).
fn parse_task(html: &str, id: u64) -> Option<Task> {
    let title = TITLE.captures(html).and_then(|c| c.get(1)).map(|m| html_text(m.as_str()))?;
    let label = title
        .find(&format!("T{id}"))
        .and_then(|start| title.get(start..)?.split_once(' ').map(|(_, rest)| rest.trim().to_string()))
        .filter(|label| !label.is_empty())
        .unwrap_or(title);
    let status = match HEADER.captures(html).and_then(|c| c.get(1)) {
        Some(header) => match STATUS.captures(header.as_str()).and_then(|c| c.get(1)) {
            Some(tag) if html_text(tag.as_str()).to_lowercase().contains("closed") => "CLOSED",
            _ => "OPEN",
        },
        None => "OPEN",
    };
    let mut times: Vec<String> =
        TIMESTAMP.captures_iter(html).filter_map(|c| c.get(1).map(|m| m.as_str().to_string())).collect();
    times.sort();
    let description = REMARKUP
        .captures(html)
        .and_then(|c| c.get(1))
        .map(|m| html_text(m.as_str()))
        .unwrap_or_default()
        .chars()
        .take(MAX_DESCRIPTION)
        .collect();
    let user = AUTHOR
        .captures(html)
        .and_then(|c| c.get(1))
        .and_then(|m| PERSON.captures(m.as_str()))
        .and_then(|c| c.get(1))
        .map(|m| html_text(m.as_str()))
        .filter(|name| !name.is_empty());
    Some(Task {
        url: format!("{TASK_URL}{id}"),
        label,
        status,
        date_created: times.first().cloned(),
        date_last: times.last().cloned(),
        description,
        user,
    })
}

/// Visible text of an HTML fragment.
fn html_text(html: &str) -> String {
    crate::text::collapse_whitespace(&unescape_html(TAG.replace_all(html, " ").as_ref()))
}

/// A new issue only for an open task that names a tool. Closed tasks are not
/// imported; a stored task that later closes is updated by `store_task`.
fn should_create(task: &Task, tool: Option<u64>) -> bool {
    task.status == "OPEN" && tool.is_some()
}

/// Creates an open task's issue, or updates a stored one (including closing it).
async fn store_task(conn: &mut Conn, task: &Task, tool: Option<u64>) -> Result<()> {
    let known: Option<u64> =
        conn.exec_first("SELECT id FROM issue WHERE site='PHABRICATOR' AND url=?", (&task.url,)).await?;
    let Some(issue_id) = known else {
        if !should_create(task, tool) {
            return Ok(());
        }
        let issue = NewIssue {
            label: task.label.clone(),
            status: task.status.to_string(),
            date_created: task.date_created.clone(),
            date_last: task.date_last.clone(),
            site: "PHABRICATOR",
            url: db_url(&task.url),
            description: task.description.clone(),
            tool,
            users: task.user.iter().cloned().collect(),
            urls: super::urls(&task.description),
        };
        let mut tx = conn.start_transaction(Default::default()).await?;
        create_issue(&mut tx, &issue).await?;
        tx.commit().await?;
        return Ok(());
    };

    let mut tx = conn.start_transaction(Default::default()).await?;
    let description_id = text_id(&mut tx, &task.description).await?;
    let current: Option<(String,)> = tx.exec_first("SELECT status FROM issue WHERE id=?", (issue_id,)).await?;
    let was_closed = current.as_ref().is_some_and(|(status,)| status == "CLOSED");
    tx.exec_drop(
        "UPDATE issue SET label=?, description_text_id=?,
           date_created=COALESCE(date_created, ?),
           date_last=COALESCE(GREATEST(date_last, ?), date_last, ?),
           tool=COALESCE(tool, ?)
         WHERE id=?",
        (
            db_label(&task.label),
            description_id,
            task.date_created.as_deref(),
            task.date_last.as_deref(),
            task.date_last.as_deref(),
            tool,
            issue_id,
        ),
    )
    .await?;
    let urls = super::urls(&task.description);
    upsert_urls(&mut tx, issue_id, &urls).await?;
    if let Some(user) = &task.user {
        upsert_users(&mut tx, issue_id, "PHABRICATOR", std::iter::once(user.as_str())).await?;
    }
    tx.commit().await?;
    // A task may close an issue, but a closed issue stays closed: that is the
    // maintainer's last word. The change is logged like a manual one.
    if task.status == "CLOSED" && !was_closed {
        issues::set_status(conn, issue_id, "CLOSED", MAINTAINER).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TASK: &str = r#"<title>⚓ T440708 Mix&#039;n&#039;match: Temporary DB size increase</title>
        <div class="phui-header-subheader"><span class="phui-tag-view"><span class="phui-tag-core "><span class="visual-only phui-icon-view phui-font-fa fa-check-square-o" aria-hidden="true"></span>Closed, Resolved</span></span></div>
        <span class="print-only">2026-10-09 13:07:01 (UTC+0)</span>
        <span class="print-only">2026-10-15 14:41:12 (UTC+0)</span>
        <div class="phui-curtain-panel-header">Authored By</div>
        <a class="phui-handle phui-link-person" href="/p/magnusmanske/">magnusmanske</a>
        <div class="phabricator-remarkup">Mix&#039;n&#039;match is the <b>second-largest</b> toolsdb user.</div>"#;

    #[test]
    fn parses_a_public_task() {
        let task = parse_task(TASK, 440708).expect("task");
        assert_eq!(task.label, "Mix'n'match: Temporary DB size increase");
        assert_eq!(task.status, "CLOSED");
        assert_eq!(task.date_created.as_deref(), Some("2026-10-09 13:07:01"));
        assert_eq!(task.date_last.as_deref(), Some("2026-10-15 14:41:12"));
        assert_eq!(task.user.as_deref(), Some("magnusmanske"));
        assert_eq!(task.description, "Mix'n'match is the second-largest toolsdb user.");
    }

    #[test]
    fn a_status_icon_does_not_hide_the_status_text() {
        let html = r#"<title>⚓ T1 Example</title>
            <div class="phui-header-subheader"><span class="phui-tag-core ">
            <span class="visual-only phui-icon-view phui-font-fa fa-check-square-o" aria-hidden="true"></span>Closed, Resolved</span></div>"#;
        assert_eq!(parse_task(html, 1).expect("task").status, "CLOSED");
    }

    #[test]
    fn an_open_task_has_an_open_status() {
        let html = TASK.replace("Closed, Resolved", "Open, Needs Triage");
        assert_eq!(parse_task(&html, 440708).expect("task").status, "OPEN");
    }

    #[test]
    fn only_open_tool_tasks_are_imported() {
        let open = parse_task(&TASK.replace("Closed, Resolved", "Open"), 440708).expect("task");
        let closed = parse_task(TASK, 440708).expect("task");
        assert!(should_create(&open, Some(195)));
        assert!(!should_create(&open, None));
        assert!(!should_create(&closed, Some(195)));
    }

    #[test]
    fn task_ids_come_from_links_and_stored_urls() {
        let html = r#"<a href="/T1">one</a><a href="/T22">two</a><a href="/T1">again</a>"#;
        let ids: HashSet<u64> = TASK_LINK.captures_iter(html).filter_map(|c| c.get(1)?.as_str().parse().ok()).collect();
        assert_eq!(ids, HashSet::from([1, 22]));
        assert_eq!(task_id("https://phabricator.wikimedia.org/T42"), Some(42));
        assert_eq!(task_id("https://example.org/"), None);
    }
}
