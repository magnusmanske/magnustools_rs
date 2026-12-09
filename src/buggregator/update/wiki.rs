//! Issues from the watched wiki talk pages.

use super::{
    NewIssue, ToolMatcher, create_issue, db_label, db_url, format_time, sections, signature_times, trim_markup,
    upsert_urls, upsert_users, urls, wiki_users,
};
use crate::buggregator::MAINTAINER;
use crate::buggregator::issues::{self, text_id};
use crate::mediawiki;
use crate::state::AppState;
use crate::wiki::{Wiki, wiki_urlencode};
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use wikimisc::mysql_async::Conn;
use wikimisc::mysql_async::prelude::Queryable;

/// Newsletter sections in a filtered venue mention tools without reporting a
/// problem.
const IGNORED_SECTION_PREFIXES: &[&str] =
    &["last month in technical changes", "newsletter", "tech news", "wikidata weekly summary", "wikimedia highlights"];

/// Every section of the watched talk pages is an issue. Sections are
/// refreshed on every run, so replies, dates and descriptions do not go stale.
/// `all_modes` includes the filtered village-pump pages and wishlist
/// proposals; the hourly runs only refresh the ordinary talk pages.
pub(super) async fn from_wiki_pages(
    state: &AppState,
    conn: &mut Conn,
    tools: &ToolMatcher,
    all_modes: bool,
) -> Result<()> {
    ensure_section_column(conn).await?;
    let query = if all_modes {
        "SELECT id, wiki, page, tool_hint, mode FROM wiki_page"
    } else {
        "SELECT id, wiki, page, tool_hint, mode FROM wiki_page WHERE mode='SECTIONS'"
    };
    let pages: Vec<(u64, String, String, Option<u64>, String)> = conn.query(query).await?;
    for (page_id, dbname, page, tool_hint, mode) in pages {
        let wiki = match Wiki::from_dbname(&dbname) {
            Ok(wiki) => wiki,
            Err(e) => {
                tracing::warn!("wiki update: skipping {dbname}/{page}: {e:#}");
                continue;
            }
        };
        let text = match mediawiki::page_wikitext(&state.http, &wiki, &page).await {
            Ok(text) => text.unwrap_or_default(),
            Err(e) => {
                tracing::warn!("wiki update: skipping {dbname}/{page}: {e:#}");
                continue;
            }
        };
        let sections = match mode.as_str() {
            // A single discussion page, such as a Community Wishlist proposal.
            "PAGE" => vec![(page_label(&page, &text), text.clone())],
            _ => sections(&text),
        };
        // The Nth section with a given heading; duplicate headings are separate issues.
        let mut occurrences: HashMap<String, u32> = HashMap::new();
        // Issues still represented by a section on this page; the others close.
        let mut seen: HashSet<u64> = HashSet::new();
        for (label, wikitext) in sections {
            let section = if mode == "PAGE" {
                0
            } else {
                let count = occurrences.entry(label.clone()).or_insert(0);
                let section = *count;
                *count += 1;
                section
            };
            let lower_label = label.to_lowercase();
            if mode == "TOOL_SECTIONS" && IGNORED_SECTION_PREFIXES.iter().any(|prefix| lower_label.starts_with(prefix))
            {
                continue;
            }
            // A village pump or wish page is mostly about other things; only
            // mentions of one of the tools are issues. A wish carries its tool
            // as a hint; a bot-request heading must name the tool; elsewhere a
            // tool URL in the body is also evidence.
            let tool = match mode.as_str() {
                "PAGE" => tool_hint,
                "TOOL_SECTIONS" if is_bot_requests(&page) => tools.find_strict(&label),
                "TOOL_SECTIONS" => tools.filtered_tool(&label, &wikitext),
                _ => tools.section_tool(&page, &label, &wikitext, tool_hint),
            };
            if matches!(mode.as_str(), "PAGE" | "TOOL_SECTIONS") && tool.is_none() {
                continue;
            }
            // `date_last` is a SQL timestamp; mysql_common does not convert
            // its `Date` value to `String`, so format it in SQL for the
            // textual comparison in `reopen_on_reply`.
            // A whole page has one issue; its heading may change without
            // creating a second issue, so it is found by the page mapping.
            let known: Option<(u64, String, Option<String>, String)> = if mode == "PAGE" {
                conn.exec_first(
                    "SELECT issue.id, issue.status, DATE_FORMAT(issue.date_last, '%Y-%m-%d %H:%i:%s'), wiki_issue.wikitext
                     FROM issue JOIN wiki_issue ON issue_id=issue.id
                     WHERE site='WIKI' AND wiki_page_id=?",
                    (page_id,),
                )
                .await?
            } else {
                conn.exec_first(
                    "SELECT issue.id, issue.status, DATE_FORMAT(issue.date_last, '%Y-%m-%d %H:%i:%s'), wiki_issue.wikitext
                     FROM issue JOIN wiki_issue ON issue_id=issue.id
                     WHERE site='WIKI' AND label=? AND wiki_page_id=? AND section=?",
                    (db_label(&label), page_id, section),
                )
                .await?
            };
            let times = signature_times(&wikitext);
            let url = if mode == "PAGE" {
                format!("https://{}/wiki/{}", wiki.host(), wiki_urlencode(&page))
            } else {
                // Duplicate headings get `_2`, `_3`, … anchors, as MediaWiki numbers them.
                let anchor = if section == 0 { label.clone() } else { format!("{label}_{}", section + 1) };
                format!("https://{}/wiki/{}#{}", wiki.host(), wiki_urlencode(&page), wiki_urlencode(&anchor))
            };
            let issue = NewIssue {
                url: db_url(&url),
                tool,
                status: "OPEN".to_string(),
                date_created: times.iter().min().map(format_time),
                date_last: times.iter().max().map(format_time),
                site: "WIKI",
                description: if mode == "PAGE" { page_description(&wikitext) } else { trim_markup(&wikitext) },
                users: wiki_users(&wikitext),
                urls: urls(&wikitext),
                label,
            };
            match known {
                Some((issue_id, status, old_last, stored)) => {
                    seen.insert(issue_id);
                    // Nothing changed since the last run; no need to rewrite it.
                    if stored == wikitext {
                        continue;
                    }
                    update_wiki_issue(conn, issue_id, &issue, &wikitext).await?;
                    reopen_on_reply(conn, issue_id, &status, old_last.as_deref(), &issue, &wikitext).await?;
                }
                None => {
                    let mut tx = conn.start_transaction(Default::default()).await?;
                    let issue_id = create_issue(&mut tx, &issue).await?;
                    seen.insert(issue_id);
                    tx.exec_drop(
                        "INSERT INTO wiki_issue (wiki_page_id, section, issue_id, wikitext) VALUES (?, ?, ?, ?)
                         ON DUPLICATE KEY UPDATE wikitext=VALUES(wikitext)",
                        (page_id, section, issue_id, &wikitext),
                    )
                    .await?;
                    tx.commit().await?;
                }
            }
        }
        close_removed_sections(conn, page_id, &seen).await?;
    }
    Ok(())
}

/// Issues on a page whose section has gone (archived or removed) are closed.
async fn close_removed_sections(conn: &mut Conn, page_id: u64, seen: &HashSet<u64>) -> Result<()> {
    let known: Vec<u64> = conn
        .exec(
            "SELECT issue.id FROM issue JOIN wiki_issue ON issue_id=issue.id
             WHERE site='WIKI' AND wiki_issue.wiki_page_id=? AND issue.status='OPEN'",
            (page_id,),
        )
        .await?;
    for issue_id in known.into_iter().filter(|issue_id| !seen.contains(issue_id)) {
        issues::set_status(conn, issue_id, "CLOSED", MAINTAINER).await?;
    }
    Ok(())
}

/// Adds `wiki_issue.section` on an existing database. Safe to run repeatedly.
async fn ensure_section_column(conn: &mut Conn) -> Result<()> {
    let exists: Option<(String,)> = conn
        .exec_first(
            "SELECT COLUMN_NAME FROM information_schema.COLUMNS
             WHERE TABLE_SCHEMA=DATABASE() AND TABLE_NAME='wiki_issue' AND COLUMN_NAME='section'",
            (),
        )
        .await?;
    if exists.is_none() {
        conn.query_drop(
            "ALTER TABLE wiki_issue
               ADD COLUMN section int(10) unsigned NOT NULL DEFAULT 0 AFTER wiki_page_id,
               ADD KEY page_section (wiki_page_id, section)",
        )
        .await?;
    }
    Ok(())
}

/// Bot-request pages mostly ask for a task to be run, so only a heading that
/// names the tool is a tool issue.
fn is_bot_requests(page: &str) -> bool {
    let page = page.to_lowercase();
    page.contains("bot request") || page.contains("bots/anfragen")
}

/// A whole page's issue label: the wish template's title, else its first
/// heading, else the page title.
fn page_label(page: &str, text: &str) -> String {
    wish_value(text, "title")
        .map(|title| trim_markup(&title).trim().to_string())
        .filter(|title| !title.is_empty())
        .or_else(|| sections(text).into_iter().next().map(|(label, _)| label).filter(|label| !label.is_empty()))
        .unwrap_or_else(|| page.to_string())
}

/// A whole page's description: the wish template's description, else the
/// page text with markup removed.
fn page_description(text: &str) -> String {
    wish_value(text, "description")
        .map(|description| trim_markup(&description).trim().to_string())
        .filter(|description| !description.is_empty())
        .unwrap_or_else(|| trim_markup(text))
}

/// A named parameter of a `{{#CommunityRequests: wish ...}}` template. Values
/// may span lines; a line starting with `|` or `}}` ends the value.
pub(super) fn wish_value(text: &str, key: &str) -> Option<String> {
    let mut value: Option<String> = None;
    for line in text.lines() {
        let line = line.trim_start();
        if let Some(rest) = line.strip_prefix('|') {
            match rest.split_once('=') {
                Some((name, rest)) if name.trim().eq_ignore_ascii_case(key) => {
                    value = Some(rest.trim().to_string());
                }
                _ if value.is_some() => break,
                _ => {}
            }
        } else if line.starts_with("}}") {
            break;
        } else if let Some(value) = value.as_mut() {
            value.push('\n');
            value.push_str(line);
        }
    }
    value.map(|value| value.trim().to_string()).filter(|value| !value.is_empty())
}

/// Refreshes a known wiki issue without touching its status (closing is
/// `tidy`'s decision). Missing users and URLs are added; existing ones stay.
async fn update_wiki_issue(conn: &mut Conn, issue_id: u64, issue: &NewIssue, wikitext: &str) -> Result<()> {
    let mut tx = conn.start_transaction(Default::default()).await?;
    let description_id = text_id(&mut tx, &issue.description).await?;
    tx.exec_drop(
        "UPDATE issue SET label=?, url=?, description_text_id=?,
           date_created=COALESCE(date_created, ?),
           date_last=COALESCE(GREATEST(date_last, ?), date_last, ?),
           tool=COALESCE(tool, ?)
         WHERE id=?",
        (
            db_label(&issue.label),
            &issue.url,
            description_id,
            issue.date_created.as_deref(),
            issue.date_last.as_deref(),
            issue.date_last.as_deref(),
            issue.tool,
            issue_id,
        ),
    )
    .await?;
    tx.exec_drop("UPDATE wiki_issue SET wikitext=? WHERE issue_id=?", (wikitext, issue_id)).await?;
    upsert_urls(&mut tx, issue_id, &issue.urls).await?;
    upsert_users(&mut tx, issue_id, issue.site, issue.users.iter().map(String::as_str)).await?;
    tx.commit().await?;
    Ok(())
}

/// A thread that got a reply after the maintainer's last word was closed by
/// `tidy`; a new reply reopens it. Manual closes by anyone else stay closed.
async fn reopen_on_reply(
    conn: &mut Conn,
    issue_id: u64,
    status: &str,
    old_last: Option<&str>,
    issue: &NewIssue,
    wikitext: &str,
) -> Result<()> {
    let newer = match (issue.date_last.as_deref(), old_last) {
        (Some(new), Some(old)) => new > old,
        (Some(_), None) => true,
        (None, _) => false,
    };
    if status != "CLOSED" || !newer {
        return Ok(());
    }
    let last_close: Option<(String, String)> = conn
        .exec_first(
            "SELECT u.name, t.text FROM log l
             JOIN user u ON u.id=l.user_id JOIN text t ON t.id=l.text_id
             WHERE l.issue_id=? AND l.event='STATUS' ORDER BY l.id DESC LIMIT 1",
            (issue_id,),
        )
        .await?;
    let closed_by_maintenance = last_close.is_some_and(|(user, text)| user == MAINTAINER && text == "CLOSED");
    let last_line_is_maintainer =
        wikitext.trim().lines().last().is_some_and(|line| super::MAINTAINER_SIGNATURE.is_match(line));
    if closed_by_maintenance && !last_line_is_maintainer {
        issues::set_status(conn, issue_id, "OPEN", MAINTAINER).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const WISH: &str = "{{#CommunityRequests: wish\n| status = open\n\
        | title = <translate><!--T:1--> Add [[Reading Lists]]</translate>\n\
        | description = First line\nsecond line\n| proposer = Example\n}}";

    #[test]
    fn wish_pages_use_the_template_title_and_description() {
        assert_eq!(page_label("Community Wishlist/W1", WISH), "Add Reading Lists");
        assert_eq!(page_description(WISH), "First line\nsecond line");
    }

    #[test]
    fn bot_request_pages_are_recognised() {
        assert!(is_bot_requests("Wikipedia:Bot requests"));
        assert!(is_bot_requests("Wikipedia:Bots/Anfragen"));
        assert!(!is_bot_requests("Wikipedia:Village pump (technical)"));
    }

    #[test]
    fn a_plain_page_falls_back_to_its_page_name() {
        assert_eq!(page_label("Talk:Example", "== A heading ==\ntext"), "A heading");
        assert_eq!(page_label("Talk:Example", "text"), "Talk:Example");
    }
}
