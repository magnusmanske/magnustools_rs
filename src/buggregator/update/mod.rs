//! The buggregator update: issues from wiki talk pages, GitHub, Codeberg,
//! Phabricator and the Community Wishlist; tool data from Toolhub; and some
//! tidying up. Each step runs even if an earlier one failed.
//!
//! The job runs hourly. Wiki talk pages are checked every run; GitHub also
//! runs hourly when a token is configured; the sources with strict upstream
//! limits (Toolhub, Wikidata, the wishlist) run once a day, and Phabricator
//! every three hours.

mod forge;
mod phabricator;
mod tidy;
mod toolhub;
mod webstatus;
mod wiki;
mod wishlist;

pub use tidy::maintenance;
pub use toolhub::toolhub;
pub use webstatus::web_status;

use super::issues::text_id;
use crate::regex;
use crate::state::AppState;
use anyhow::Result;
use chrono::{NaiveDate, NaiveDateTime, NaiveTime, Timelike, Utc};
use regex::{Regex, RegexSet};
use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;
use wikimisc::mysql_async::Conn;
use wikimisc::mysql_async::prelude::Queryable;

/// Tool names too common to recognise a tool by.
const IGNORE_TOOL_NAMES: &[&str] = &["data", "toolforge"];

/// Names common enough that a passing mention is not evidence of the tool.
/// This only affects the filtered village-pump/wishlist scans; a page that
/// belongs to a tool uses its `tool_hint` instead.
const GENERIC_TOOL_NAMES: &[&str] = &[
    "alias",
    "around",
    "author sort",
    "awarder",
    "beacon",
    "best cats",
    "bong",
    "cas",
    "commons",
    "compare lists",
    "country stats",
    "creator",
    "data",
    "deep insight",
    "dynamic",
    "familiar",
    "files in category",
    "filter done",
    "gender",
    "get article intro",
    "get distinct authors",
    "get item names",
    "gnd",
    "gulp",
    "harvest templates",
    "herding sheep",
    "importer",
    "index",
    "ke",
    "last changed items",
    "legacy",
    "linked items",
    "logger",
    "magpie",
    "main",
    "missing props",
    "metronom",
    "mobile game",
    "new items",
    "no information",
    "not in the other language",
    "out of sight",
    "papers",
    "pauken",
    "pdf",
    "picturesque",
    "pipeline",
    "project stats",
    "projector",
    "quest",
    "quick counter",
    "random image commons subcat",
    "related properties",
    "referee",
    "relations",
    "relator",
    "resolver",
    "sources",
    "spacer",
    "stats",
    "structured data on commons",
    "tabletop",
    "the usual suspects",
    "test",
    "tour",
    "transparent",
    "tree",
    "tusc",
    "unused files",
    "user edits",
    "visual tool",
    "what else?",
];

/// Tools that edit through a shared bot account. On a page without a tool
/// hint, a section often names the invoking tool instead of the account, so
/// these aliases are checked before the generic tool-name matcher.
const BOT_INVOKERS: &[(&str, &[&str])] = &[
    ("Mix-n-Match", &["mix'n'match", "mix-n-match", "mix-and-match", "mixnmatch", "mix and match"]),
    ("sourcemd", &["sourcemd", "source md", "orcidator"]),
];

pub(super) static MAINTAINER_SIGNATURE: LazyLock<Regex> = LazyLock::new(|| regex(r"\bMagnus[ _]Manske\b"));

/// Whether the maintainer signed the last line of a wiki thread.
pub(super) fn maintainer_had_the_last_word(wikitext: &str) -> bool {
    wikitext.trim().lines().last().is_some_and(|line| MAINTAINER_SIGNATURE.is_match(line))
}

/// `full` runs every source now (manual runs); the scheduled hourly runs use
/// the time-based cadence below.
pub async fn update(state: &AppState, full: bool) -> Result<()> {
    let mut conn = state.tool_db.conn().await?;
    let tools = ToolMatcher::load(&mut conn).await?;
    let hour = Utc::now().hour();
    let daily = full || hour == 3;
    let github = daily || state.config.github_token.is_some();
    let phabricator = full || hour.is_multiple_of(3);
    let steps: [(&str, Result<()>); 8] = [
        ("wishlist", if daily { wishlist::discover(state, &mut conn, &tools).await } else { Ok(()) }),
        ("wiki pages", wiki::from_wiki_pages(state, &mut conn, &tools, daily).await),
        (
            "Phabricator",
            if phabricator { phabricator::from_phabricator(state, &mut conn, &tools).await } else { Ok(()) },
        ),
        ("GitHub", if github { forge::from_forge(state, &mut conn, forge::Forge::GitHub).await } else { Ok(()) }),
        ("Codeberg", if daily { forge::from_forge(state, &mut conn, forge::Forge::Codeberg).await } else { Ok(()) }),
        ("Toolhub", if daily { toolhub::toolhub(state, &mut conn).await } else { Ok(()) }),
        ("Wikidata tool items", if daily { toolhub::wikidata_tool_items(state, &mut conn).await } else { Ok(()) }),
        ("maintenance", tidy::tidy(&mut conn, &tools).await),
    ];
    for (step, result) in steps {
        if let Err(e) = result {
            tracing::error!("buggregator update, {step}: {e:#}");
        }
    }
    Ok(())
}

/// An issue to store.
#[derive(Debug, Default)]
struct NewIssue {
    label: String,
    status: String,
    date_created: Option<String>,
    date_last: Option<String>,
    site: &'static str,
    /// Fits the `varchar(255)` url column (see `db_url`).
    url: String,
    description: String,
    tool: Option<u64>,
    /// The first one created the issue.
    users: Vec<String>,
    urls: Vec<String>,
}

async fn create_issue(conn: &mut impl Queryable, issue: &NewIssue) -> Result<u64> {
    let description_id = text_id(conn, &issue.description).await?;
    conn.exec_drop(
        "INSERT INTO issue (label, status, date_created, date_last, site, url, description_text_id, tool, priority)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, 'NORMAL')
         ON DUPLICATE KEY UPDATE id=LAST_INSERT_ID(id)",
        (
            db_label(&issue.label),
            &issue.status,
            issue.date_created.as_deref(),
            issue.date_last.as_deref(),
            issue.site,
            &issue.url,
            description_id,
            issue.tool,
        ),
    )
    .await?;
    let issue_id = super::last_id(conn).await?;
    upsert_urls(conn, issue_id, &issue.urls).await?;
    upsert_users(conn, issue_id, issue.site, issue.users.iter().map(String::as_str)).await?;
    Ok(issue_id)
}

/// The `varchar(255)` columns hold this many characters at most.
const MAX_TEXT_CHARS: usize = 255;

/// Text for the `varchar(255)` label column; truncated the same way when
/// looking an issue up, so a long heading does not create a new row each run.
fn db_label(text: &str) -> String {
    text.chars().take(MAX_TEXT_CHARS).collect()
}

/// A URL for the `varchar(255)` url columns. A canonical issue URL that is
/// longer (a wiki section with a huge heading) still opens its page, at worst
/// without the full section anchor.
fn db_url(url: &str) -> String {
    url.chars().take(MAX_TEXT_CHARS).collect()
}

async fn user_id(conn: &mut impl Queryable, name: &str, site: &str) -> Result<u64> {
    let name = if site == "WIKI" { name.replace('_', " ") } else { name.to_string() };
    let name = name.trim();
    conn.exec_drop(
        "INSERT INTO user (name, site) VALUES (?, ?)
         ON DUPLICATE KEY UPDATE id=LAST_INSERT_ID(id)",
        (name, site),
    )
    .await?;
    super::last_id(conn).await
}

/// Links an issue to `urls`; repeating one is harmless.
async fn upsert_urls(conn: &mut impl Queryable, issue_id: u64, urls: &[String]) -> Result<()> {
    for url in urls {
        conn.exec_drop(
            "INSERT INTO url_issue (url, issue_id) VALUES (?, ?)
             ON DUPLICATE KEY UPDATE url=VALUES(url)",
            (url, issue_id),
        )
        .await?;
    }
    Ok(())
}

/// Links an issue to `users`; the first one (who created it) stays the creator.
async fn upsert_users<'a>(
    conn: &mut impl Queryable,
    issue_id: u64,
    site: &str,
    users: impl IntoIterator<Item = &'a str>,
) -> Result<()> {
    let mut seen = HashSet::new();
    for (index, name) in users.into_iter().enumerate() {
        let id = user_id(conn, name, site).await?;
        if seen.insert(id) {
            let role = if index == 0 { "CREATOR" } else { "UNKNOWN" };
            conn.exec_drop(
                "INSERT INTO user_issue (user_id, issue_id, role) VALUES (?, ?, ?)
                 ON DUPLICATE KEY UPDATE role=IF(role='CREATOR', 'CREATOR', VALUES(role))",
                (id, issue_id, role),
            )
            .await?;
        }
    }
    Ok(())
}

static HEADING: LazyLock<Regex> = LazyLock::new(|| regex(r"^\s*={2,}\s*(.+?)\s*={2,}\s*$"));
static COMMENT: LazyLock<Regex> = LazyLock::new(|| regex(r"(?s)<!--.*?-->"));
static SIGNATURE_TIME: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(\d{2}):(\d{2}), (\d{1,2})\.* (\S+) (\d{4}) \([A-Z]+\)"));
static URL: LazyLock<Regex> = LazyLock::new(|| regex(r"\bhttps?://[^\s()<>]+(?:\([\w\d]+\)|([^[:punct:]\s]|/))"));
static USER_LINK: LazyLock<Regex> = LazyLock::new(|| regex(r"\[\[(?:User|Benutzer):(.+?)(?:\||\]\])"));

/// `(heading, text)` of each section with a heading; trimmed.
fn sections(text: &str) -> Vec<(String, String)> {
    let mut sections = vec![];
    let mut current: Option<(String, String)> = None;
    for line in text.lines() {
        if let Some(heading) = HEADING.captures(line).and_then(|c| c.get(1)) {
            sections.extend(current.take());
            current = Some((heading.as_str().trim().to_string(), String::new()));
        } else if let Some((_, body)) = current.as_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    sections.extend(current);
    sections.into_iter().map(|(label, body)| (label, body.trim().to_string())).filter(|(l, _)| !l.is_empty()).collect()
}

/// When the comments were signed: `12:34, 5 May 2024 (UTC)`, also German.
/// Comments are skipped, so a `DoNotArchiveUntil` date does not count as a reply.
fn signature_times(wikitext: &str) -> Vec<NaiveDateTime> {
    let wikitext = COMMENT.replace_all(wikitext, "");
    SIGNATURE_TIME
        .captures_iter(&wikitext)
        .filter_map(|c| {
            let number = |i: usize| c.get(i)?.as_str().parse::<u32>().ok();
            let month = month_number(c.get(4)?.as_str())?;
            let year = i32::try_from(number(5)?).ok()?;
            let date = NaiveDate::from_ymd_opt(year, month, number(3)?)?;
            Some(date.and_time(NaiveTime::from_hms_opt(number(1)?, number(2)?, 0)?))
        })
        .collect()
}

fn month_number(name: &str) -> Option<u32> {
    let short: String = name.to_lowercase().chars().take(3).collect();
    let months = [
        ("jan", 1),
        ("feb", 2),
        ("mar", 3),
        ("mär", 3),
        ("apr", 4),
        ("may", 5),
        ("mai", 5),
        ("jun", 6),
        ("jul", 7),
        ("aug", 8),
        ("sep", 9),
        ("oct", 10),
        ("okt", 10),
        ("nov", 11),
        ("dec", 12),
        ("dez", 12),
    ];
    months.iter().find(|(m, _)| *m == short).map(|(_, n)| *n)
}

fn format_time(time: &NaiveDateTime) -> String {
    time.format("%Y-%m-%d %H:%M:%S").to_string()
}

static PIPED_OR_ANCHOR_LINK: LazyLock<Regex> = LazyLock::new(|| regex(r"\[\[(.+?)[#|].*?\]\]"));
static LINK: LazyLock<Regex> = LazyLock::new(|| regex(r"\[\[(.+?)\]\]"));
static TEMPLATE: LazyLock<Regex> = LazyLock::new(|| regex(r"\{\{(.+?)\}\}"));
static TAG: LazyLock<Regex> = LazyLock::new(|| regex(r"<.*?>"));

/// Wikitext with links as their targets, and no templates or tags.
fn trim_markup(wikitext: &str) -> String {
    let text = PIPED_OR_ANCHOR_LINK.replace_all(wikitext, "$1");
    let text = LINK.replace_all(&text, "$1");
    let text = TEMPLATE.replace_all(&text, "");
    TAG.replace_all(&text, "").into_owned()
}

/// URLs in a text that fit the `varchar(255)` column. A longer URL cannot be
/// stored; truncating it would make a misleading link, so it is dropped (it is
/// still part of the description).
fn urls(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    URL.find_iter(text)
        .map(|m| m.as_str().to_string())
        .filter(|url| url.chars().count() <= MAX_TEXT_CHARS)
        .filter(|url| seen.insert(url.clone()))
        .collect()
}

/// Users linked in the text, in order; the first one opened the section.
fn wiki_users(wikitext: &str) -> Vec<String> {
    USER_LINK
        .captures_iter(wikitext)
        .filter_map(|c| c.get(1).map(|m| m.as_str().trim().to_string()))
        .filter(|name| !name.is_empty())
        .collect()
}

/// The page title without its namespace and subpage.
fn page_subject(page: &str) -> &str {
    page.split_once(':').map_or(page, |(_, subject)| subject).split('/').next().unwrap_or_default().trim()
}

/// A tool URL without its scheme or trailing slash, for matching links in
/// discussion text. Host-only tokens are short and lose against path tokens.
fn url_token(url: &str) -> Option<String> {
    let url = url.split(',').next_back()?.trim();
    let parsed = url::Url::parse(url).ok()?;
    let mut token = parsed.host_str()?.trim_start_matches("www.").to_lowercase();
    let path = parsed.path().trim_end_matches('/');
    token.push_str(path);
    (token.len() >= 8).then_some(token)
}

/// A tool name pattern with word-ish boundaries, not `\b`: tool names may
/// start or end with punctuation (`what else?`), where `\b` never matches.
/// The boundaries are ASCII classes: Unicode `\W` expands to a huge class in
/// every pattern, and with the current tool count the set exceeds the regex
/// size limit and fails to compile.
fn tool_pattern(name: &str) -> String {
    format!(r"(?i)(?:^|[^A-Za-z0-9_]){}(?:[^A-Za-z0-9_]|$)", regex::escape(name))
}

/// Recognises tools by name in a text: when exactly one (unambiguous) tool name occurs.
struct ToolMatcher {
    matchers: RegexSet,
    matcher_ids: Vec<u64>,
    strict_matchers: RegexSet,
    strict_ids: Vec<u64>,
    urls: Vec<(String, u64)>,
    ids: BTreeMap<String, u64>,
}

impl ToolMatcher {
    async fn load(conn: &mut Conn) -> Result<Self> {
        let tools: Vec<(u64, String, String, bool)> = conn.query("SELECT id, name, url, is_active FROM tool").await?;
        let active_ids: HashSet<u64> = tools.iter().filter(|(.., active)| *active).map(|(id, ..)| *id).collect();
        let mut by_name: BTreeMap<String, Vec<u64>> = BTreeMap::new();
        let mut ids = BTreeMap::new();
        for (id, name, _, _) in &tools {
            by_name.entry(name.replace('_', " ").to_lowercase().trim().to_string()).or_default().push(*id);
        }
        let mut matchers = vec![];
        let mut matcher_ids = vec![];
        let mut strict_matchers = vec![];
        let mut strict_ids = vec![];
        for (name, tool_ids) in by_name {
            if tool_ids.len() != 1 || name.is_empty() || IGNORE_TOOL_NAMES.contains(&name.as_str()) {
                continue;
            }
            let Some(id) = tool_ids.first().copied() else { continue };
            let pattern = tool_pattern(&name);
            if active_ids.contains(&id) && !GENERIC_TOOL_NAMES.contains(&name.as_str()) {
                strict_matchers.push(pattern.clone());
                strict_ids.push(id);
            }
            matchers.push(pattern);
            matcher_ids.push(id);
            ids.insert(name, id);
        }
        let matchers = RegexSet::new(matchers)?;
        let strict_matchers = RegexSet::new(strict_matchers)?;
        let urls = tools
            .iter()
            .filter(|(.., active)| *active)
            .filter_map(|(id, _, url, _)| url_token(url).map(|token| (token, *id)))
            .collect();
        Ok(Self { matchers, matcher_ids, strict_matchers, strict_ids, urls, ids })
    }

    fn find(&self, text: &str) -> Option<u64> {
        self.find_excluding(text, None)
    }

    fn find_excluding(&self, text: &str, exclude: Option<u64>) -> Option<u64> {
        let found: HashSet<u64> = self
            .matchers
            .matches(text)
            .iter()
            .map(|index| self.matcher_ids[index])
            .filter(|id| Some(*id) != exclude)
            .collect();
        (found.len() == 1).then(|| found.into_iter().next()).flatten()
    }

    /// A match for a filtered scan: a tool URL, or a distinctive tool name.
    /// Generic names ("main", "papers") need the URL or a `tool_hint`.
    fn find_strict(&self, text: &str) -> Option<u64> {
        let lower = text.to_lowercase();
        if let Some(id) = self.find_url(&lower) {
            return Some(id);
        }
        let mut found: HashSet<u64> =
            self.strict_matchers.matches(text).iter().map(|index| self.strict_ids[index]).collect();
        // The bot account's aliases ("Mix'n'match", "mixnmatch", …) are the
        // spellings people actually use.
        for (name, aliases) in BOT_INVOKERS {
            if aliases.iter().any(|alias| lower.contains(alias))
                && let Some(id) = self.by_name(name)
            {
                found.insert(id);
            }
        }
        (found.len() == 1).then(|| found.into_iter().next()).flatten()
    }

    /// The tool whose URL is the longest one in the text. A host-only token
    /// (`magnustools.toolforge.org`) loses against a path token
    /// (`magnustools.toolforge.org/spacer`).
    fn find_url(&self, text: &str) -> Option<u64> {
        let matches: Vec<(usize, u64)> =
            self.urls.iter().filter(|(token, _)| text.contains(token)).map(|(token, id)| (token.len(), *id)).collect();
        let longest = matches.iter().map(|(len, _)| *len).max()?;
        let ids: HashSet<u64> = matches.iter().filter(|(len, _)| *len == longest).map(|(_, id)| *id).collect();
        (ids.len() == 1).then(|| ids.into_iter().next()).flatten()
    }

    fn by_name(&self, name: &str) -> Option<u64> {
        let key = name.replace('_', " ").to_lowercase();
        self.ids.get(key.trim()).copied()
    }

    /// The tool that invoked a bot, when a talk-page section names one.
    fn invoking_tool(&self, text: &str) -> Option<u64> {
        let text = text.to_lowercase();
        let found: HashSet<u64> = BOT_INVOKERS
            .iter()
            .filter(|(_, aliases)| aliases.iter().any(|alias| text.contains(alias)))
            .filter_map(|(name, _)| self.by_name(name))
            .collect();
        (found.len() == 1).then(|| found.into_iter().next()).flatten()
    }

    /// A section's tool on a page that only scans tool mentions. The heading
    /// is the strongest signal; a passing name in the body only counts with a
    /// tool URL (a section titled "Survey" should not become an issue).
    fn filtered_tool(&self, label: &str, text: &str) -> Option<u64> {
        self.find_strict(label).or_else(|| self.find_url(&text.to_lowercase()))
    }

    /// A section's tool. A page owned by a tool uses its hint as the default;
    /// otherwise the section is matched by name, ignoring the page subject's
    /// own tool, with names of bot-invoking tools taking precedence.
    fn section_tool(&self, page: &str, label: &str, text: &str, hint: Option<u64>) -> Option<u64> {
        if let Some(hint) = hint {
            return self.find(label).or_else(|| self.find(text)).or(Some(hint));
        }
        let own = self.by_name(page_subject(page));
        let find = |text: &str| self.find_excluding(text, own);
        self.invoking_tool(label).or_else(|| find(label)).or_else(|| self.invoking_tool(text)).or_else(|| find(text))
    }
}

#[cfg(test)]
mod tests {
    use super::forge::{Forge, is_issue, iso_time};
    use super::*;
    use serde_json::Value;

    #[test]
    fn the_maintainer_signed_last() {
        assert!(maintainer_had_the_last_word("A reply\n[[User:Magnus_Manske|Magnus]] 12:00, 1 May 2024 (UTC)\n"));
        assert!(!maintainer_had_the_last_word("[[User:Magnus Manske|Magnus]] 12:00\nA later reply"));
        assert!(!maintainer_had_the_last_word(""));
    }

    #[test]
    fn page_subjects() {
        assert_eq!(page_subject("User talk:Reinheitsgebot"), "Reinheitsgebot");
        assert_eq!(page_subject("Talk:Mix'n'match"), "Mix'n'match");
        assert_eq!(page_subject("User talk:Magnus Manske/tools"), "Magnus Manske");
        assert_eq!(page_subject("no namespace"), "no namespace");
    }

    #[test]
    fn talk_page_sections() {
        let text = "Intro\n== First ==\nHi [[User:Some_One|me]] 12:34, 5 May 2024 (UTC)\n\n=== Sub: x ===\nmore\n==Second==\nok";
        assert_eq!(
            sections(text),
            vec![
                ("First".to_string(), "Hi [[User:Some_One|me]] 12:34, 5 May 2024 (UTC)".to_string()),
                ("Sub: x".to_string(), "more".to_string()),
                ("Second".to_string(), "ok".to_string()),
            ]
        );
    }

    #[test]
    fn signatures() {
        let text = "a 12:34, 5 May 2024 (UTC) b 09:05, 17. Mär. 2025 (CET) c 10:00, 1 Foo 2024 (UTC)";
        let times: Vec<String> = signature_times(text).iter().map(format_time).collect();
        assert_eq!(times, vec!["2024-05-05 12:34:00", "2025-03-17 09:05:00"]);
    }

    #[test]
    fn signatures_ignore_comments() {
        let text = "<!-- [[User:DoNotArchiveUntil]] 22:26, 8 January 2035 (UTC) -->\nHi 12:34, 5 May 2024 (UTC)";
        let times: Vec<String> = signature_times(text).iter().map(format_time).collect();
        assert_eq!(times, vec!["2024-05-05 12:34:00"]);
    }

    #[test]
    fn markup_users_and_urls() {
        assert_eq!(trim_markup("See [[Foo#bar|this]], [[Baz]] {{tl|x}} <b>now</b>"), "See Foo, Baz  now");
        assert_eq!(wiki_users("by [[User:A B|A]] and [[Benutzer:C]] and [[User talk:D]]"), vec!["A B", "C"]);
        assert_eq!(
            urls("see https://x.org/a?b=1. and (http://y.org/z) and https://x.org/a?b=1"),
            vec!["https://x.org/a?b=1", "http://y.org/z"]
        );
        let long = format!("https://x.org/{}", "a".repeat(300));
        assert!(urls(&long).is_empty(), "a URL longer than the column is dropped");
    }

    #[test]
    fn forge_urls() {
        let (url, _) = Forge::Codeberg.issues_api("https://codeberg.org/magnusmanske/petscan_rs").unwrap();
        assert_eq!(
            url,
            "https://codeberg.org/api/v1/repos/magnusmanske/petscan_rs/issues?type=issues&state=open&limit=50"
        );
        let (url, _) = Forge::GitHub.issues_api("https://github.com/magnusmanske/magpie").unwrap();
        assert_eq!(url, "https://api.github.com/repos/magnusmanske/magpie/issues?state=open&per_page=100");
        assert!(Forge::Codeberg.issues_api("https://github.com/x/y").is_none());
        assert!(Forge::GitHub.issues_api("https://github.com/onlyowner").is_none());
        assert_eq!(
            Forge::Codeberg.repo_api("https://codeberg.org/magnusmanske/petscan_rs"),
            Some("https://codeberg.org/api/v1/repos/magnusmanske/petscan_rs".to_string())
        );
        assert!(Forge::GitHub.repo_api("https://github.com/x/y").is_none());
        assert_eq!(iso_time(&Value::from("2024-01-02T03:04:05Z")), Some("2024-01-02 03:04:05".to_string()));
        assert_eq!(iso_time(&Value::Null), None);
    }

    #[test]
    fn forge_urls_from_pages() {
        let expected = "https://api.github.com/repos/magnusmanske/magpie/issues?state=open&per_page=100";
        for url in [
            "https://github.com/magnusmanske/magpie/issues",
            "https://github.com/magnusmanske/magpie.git",
            "https://github.com/magnusmanske/magpie/tree/main/src",
        ] {
            assert_eq!(Forge::GitHub.issues_api(url).unwrap().0, expected);
        }
    }

    #[test]
    fn forge_issues_exclude_pull_requests() {
        let github_issue = serde_json::json!({"number": 1});
        let forgejo_issue = serde_json::json!({"number": 2, "pull_request": null});
        let pull_request = serde_json::json!({"number": 3, "pull_request": {"url": "x"}});
        assert!(is_issue(&github_issue));
        assert!(is_issue(&forgejo_issue));
        assert!(!is_issue(&pull_request));
    }

    #[test]
    fn labels_and_unicode() {
        assert_eq!(db_label("Bug 🐛 in Grüße"), "Bug 🐛 in Grüße");
        assert_eq!(db_label(&"x".repeat(300)).chars().count(), 255);
    }

    #[test]
    fn urls_fit_the_column() {
        assert_eq!(db_url("https://x.org/a"), "https://x.org/a");
        assert_eq!(db_url(&format!("https://x.org/{}", "ä".repeat(300))).chars().count(), 255);
    }

    fn matcher_set(entries: &[(&str, u64)]) -> (RegexSet, Vec<u64>) {
        let patterns: Vec<&str> = entries.iter().map(|(pattern, _)| *pattern).collect();
        (RegexSet::new(patterns).unwrap(), entries.iter().map(|(_, id)| *id).collect())
    }

    #[test]
    fn tool_patterns_match_punctuation_and_fit_the_set() {
        let pattern = tool_pattern("what else?");
        let re = Regex::new(&pattern).unwrap();
        assert!(re.is_match("Use What else? now"));
        assert!(re.is_match("what else?"));
        assert!(!re.is_match("what elsesomething"));
        assert!(!re.is_match("somethingwhat else?"));
        // With Unicode `\W` boundaries, 500 patterns exceed the size limit.
        let patterns: Vec<String> = (0..500).map(|i| tool_pattern(&format!("tool {i}"))).collect();
        assert!(RegexSet::new(patterns).is_ok());
    }

    #[test]
    fn tool_names() {
        let (matchers, matcher_ids) = matcher_set(&[(r"(?i)\bpetscan\b", 1), (r"(?i)\breasonator\b", 2)]);
        let (strict_matchers, strict_ids) = matcher_set(&[]);
        let matcher =
            ToolMatcher { matchers, matcher_ids, strict_matchers, strict_ids, urls: vec![], ids: BTreeMap::new() };
        assert_eq!(matcher.find_excluding("PetScan is slow", None), Some(1));
        assert_eq!(matcher.find_excluding("PetScan and Reasonator", None), None);
        assert_eq!(matcher.find_excluding("petscanning", None), None);
    }

    fn invoker_matcher() -> ToolMatcher {
        let (matchers, matcher_ids) = matcher_set(&[(r"(?i)\bpetscan\b", 1)]);
        let (strict_matchers, strict_ids) = matcher_set(&[]);
        ToolMatcher {
            matchers,
            matcher_ids,
            strict_matchers,
            strict_ids,
            urls: vec![],
            ids: BTreeMap::from([("mix-n-match".to_string(), 195), ("sourcemd".to_string(), 220)]),
        }
    }

    #[test]
    fn bot_invokers() {
        let matcher = invoker_matcher();
        assert_eq!(matcher.invoking_tool("via Mix'n'match"), Some(195));
        assert_eq!(matcher.invoking_tool("mixnmatch:6287"), Some(195));
        assert_eq!(matcher.invoking_tool("the SourceMD resolver"), Some(220));
        assert_eq!(matcher.invoking_tool("Mix'n'match and SourceMD"), None);
        assert_eq!(matcher.invoking_tool("PetScan"), None);
    }

    #[test]
    fn section_tool_prefers_heading_and_invokers() {
        let matcher = invoker_matcher();
        assert_eq!(matcher.section_tool("Talk:Other", "PetScan", "mentions Mix'n'match", None), Some(1));
        assert_eq!(matcher.section_tool("Talk:Other", "Some bug", "via Mix'n'match", None), Some(195));
        assert_eq!(matcher.section_tool("Talk:Other", "Some bug", "nothing", Some(375)), Some(375));
        assert_eq!(matcher.section_tool("Talk:Other", "Some bug", "nothing", None), None);
    }

    #[test]
    fn strict_matches_urls_and_skips_generic_names() {
        let (matchers, matcher_ids) = matcher_set(&[]);
        let (strict_matchers, strict_ids) = matcher_set(&[(r"(?i)\bpetscan\b", 1)]);
        let matcher = ToolMatcher {
            matchers,
            matcher_ids,
            strict_matchers,
            strict_ids,
            urls: vec![
                ("magnustools.toolforge.org".to_string(), 161),
                ("magnustools.toolforge.org/spacer".to_string(), 179),
            ],
            ids: BTreeMap::new(),
        };
        assert_eq!(matcher.find_strict("PetScan is broken"), Some(1));
        assert_eq!(matcher.find_strict("https://magnustools.toolforge.org/spacer/"), Some(179));
        assert_eq!(matcher.find_strict("the main page"), None);
    }

    #[test]
    fn section_tool_ignores_the_page_tool() {
        let (matchers, matcher_ids) = matcher_set(&[(r"(?i)\breinheitsgebot\b", 375)]);
        let (strict_matchers, strict_ids) = matcher_set(&[]);
        let matcher = ToolMatcher {
            matchers,
            matcher_ids,
            strict_matchers,
            strict_ids,
            urls: vec![],
            ids: BTreeMap::from([("reinheitsgebot".to_string(), 375)]),
        };
        assert_eq!(matcher.section_tool("User talk:Reinheitsgebot", "Reinheitsgebot bug", "nothing", None), None);
        assert_eq!(matcher.section_tool("Talk:Reinheitsgebot", "Reinheitsgebot bug", "nothing", Some(375)), Some(375));
    }
}
