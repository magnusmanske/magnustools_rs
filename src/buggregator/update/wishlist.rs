//! Community Wishlist proposals that name one of the tools.
//!
//! The wishlist has one page per wish under `Community Wishlist/W<n>`. Each
//! wish is one issue, not one issue per section, so matching pages are added
//! to `wiki_page` with `mode='PAGE'` and the normal wiki step imports them.

use super::ToolMatcher;
use super::wiki::wish_value;
use crate::state::AppState;
use anyhow::Result;
use serde_json::Value;
use wikimisc::mysql_async::Conn;
use wikimisc::mysql_async::prelude::Queryable;

const API: &str = "https://meta.wikimedia.org/w/api.php";
const PREFIX: &str = "Community Wishlist/W";
/// MediaWiki accepts at most 50 titles per query.
const BATCH: usize = 50;
/// Closed wishes are not issues any more.
const CLOSED_STATUSES: &[&str] = &["archived", "declined", "done"];

pub(super) async fn discover(state: &AppState, conn: &mut Conn, tools: &ToolMatcher) -> Result<()> {
    let titles = wish_titles(state).await?;
    for chunk in titles.chunks(BATCH) {
        let pages = wikitext(state, chunk).await?;
        for (title, text) in pages {
            if !text.contains("#CommunityRequests: wish") {
                continue;
            }
            let status = wish_value(&text, "status").unwrap_or_default().to_lowercase();
            if CLOSED_STATUSES.contains(&status.as_str()) {
                continue;
            }
            // A wish is about a tool when its title names it. Prose often
            // mentions tools as examples ("Toolhub, PetScan, ..."), which is
            // not a wish for that tool.
            let Some(tool) = tools.find_strict(&title) else { continue };
            // A wish that is no longer about the tool keeps its issue; the
            // text is refreshed by the wiki step.
            conn.exec_drop(
                "INSERT INTO wiki_page (wiki, page, tool_hint, mode) VALUES ('metawiki', ?, ?, 'PAGE')
                 ON DUPLICATE KEY UPDATE tool_hint=COALESCE(tool_hint, VALUES(tool_hint)), mode='PAGE'",
                (&title, tool),
            )
            .await?;
        }
        // The wishlist has hundreds of pages; stay clear of the API's burst limit.
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    Ok(())
}

/// Base wish pages, not their translations or `/Votes` subpages.
async fn wish_titles(state: &AppState) -> Result<Vec<String>> {
    let mut titles = vec![];
    let mut cont: Option<String> = None;
    loop {
        let mut query = vec![
            ("action", "query"),
            ("list", "allpages"),
            ("apprefix", PREFIX),
            ("apnamespace", "0"),
            ("aplimit", "500"),
            ("format", "json"),
            ("formatversion", "2"),
        ];
        if let Some(cont) = &cont {
            query.push(("apcontinue", cont.as_str()));
        }
        let json: Value = state.http.get(API).query(&query).send().await?.error_for_status()?.json().await?;
        titles.extend(
            json["query"]["allpages"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|page| page["title"].as_str())
                .filter(|title| {
                    title
                        .strip_prefix(PREFIX)
                        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
                })
                .map(str::to_string),
        );
        cont = json["continue"]["apcontinue"].as_str().map(str::to_string);
        if cont.is_none() {
            return Ok(titles);
        }
    }
}

/// `(title, wikitext)` of a batch of pages.
async fn wikitext(state: &AppState, titles: &[String]) -> Result<Vec<(String, String)>> {
    let joined = titles.join("|");
    let json: Value = state
        .http
        .get(API)
        .query(&[
            ("action", "query"),
            ("prop", "revisions"),
            ("rvprop", "content"),
            ("rvslots", "main"),
            ("titles", joined.as_str()),
            ("format", "json"),
            ("formatversion", "2"),
        ])
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    Ok(json["query"]["pages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|page| {
            let title = page["title"].as_str()?.to_string();
            let text = page["revisions"][0]["slots"]["main"]["content"].as_str()?.to_string();
            Some((title, text))
        })
        .collect())
}
