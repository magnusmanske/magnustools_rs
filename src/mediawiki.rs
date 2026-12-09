//! Common MediaWiki API calls; see [`wikimisc::wiki_api`], and the API client,
//! pages and titles from [`wikimisc::mediawiki`].

use crate::cache::TimedMap;
use crate::wiki::Wiki;
use anyhow::Result;
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::time::Duration;

pub use wikimisc::mediawiki::{Api, MediaWikiError, Page, Title};
pub use wikimisc::wiki_api::*;

/// Titles per `action=query&titles=` request, the API limit for normal users.
const MAX_TITLES: usize = 50;
/// Tool configuration pages on Meta change rarely; cache each for an hour.
static META_CONFIGS: TimedMap<String, Option<String>> = TimedMap::new(Duration::from_secs(3_600), 50);

/// The wikitext of `meta.wikimedia.org/<prefix><Language>`, if it exists.
pub async fn meta_config(http: &reqwest::Client, prefix: &str, language: &str) -> Result<Option<String>> {
    let title = format!("{prefix}{}", crate::wiki::ucfirst(language));
    let wikitext = META_CONFIGS
        .get_or_fetch(title.clone(), async || {
            let meta = Wiki::new("meta", "wikimedia")?;
            Ok::<_, anyhow::Error>(page_wikitext(http, &meta, &title).await?)
        })
        .await?;
    Ok(wikitext.as_ref().clone())
}

/// A page's wikitext and last revision.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageContent {
    pub text: String,
    /// The last revision's timestamp (`2026-11-13T12:34:56Z`), for edit forms.
    pub timestamp: String,
    pub user: String,
}

/// `YYYYMMDDHHMMSS`, MediaWiki's edit-form timestamp, for a point in time.
pub fn mw_timestamp_at(time: DateTime<Utc>) -> String {
    time.format("%Y%m%d%H%M%S").to_string()
}

/// The current time in MediaWiki's edit-form timestamp.
pub fn now_mw() -> String {
    mw_timestamp_at(Utc::now())
}

/// An ISO/RFC 3339 timestamp as MediaWiki's edit-form timestamp. A compact
/// form's digits are used if it does not parse.
pub fn mw_timestamp(iso: &str) -> String {
    match DateTime::parse_from_rfc3339(iso.trim()) {
        Ok(time) => mw_timestamp_at(time.with_timezone(&Utc)),
        Err(_) => iso.chars().filter(char::is_ascii_digit).take(14).collect(),
    }
}

/// The English file-namespace aliases: `File:` and the legacy `Image:`.
pub const FILE_NAMESPACES: &[&str] = &["file", "image"];
/// Also the German aliases, which the German-language tools accept.
pub const FILE_NAMESPACES_DE: &[&str] = &["file", "image", "datei", "bild"];

/// A file name in database form: without a `File:`/`Image:` prefix, spaces as
/// underscores, and the first letter in upper case.
pub fn file_title(input: &str) -> String {
    let input = input.trim();
    let input = strip_namespace(input, FILE_NAMESPACES).unwrap_or(input);
    crate::wiki::ucfirst(&input.trim().replace(' ', "_")).into_owned()
}

/// `Category:Some name` => `Some_name`, as the database has it.
pub fn category_title(input: &str) -> String {
    let input = input.trim();
    let without_prefix = match input.get(..9) {
        Some(prefix) if prefix.eq_ignore_ascii_case("category:") => input.get(9..).unwrap_or_default(),
        _ => input,
    };
    crate::wiki::ucfirst(&without_prefix.replace(' ', "_")).into_owned()
}

/// The key that matches an API title to a requested one: spaces for
/// underscores, and the first letter in upper case.
pub(crate) fn title_key(title: &str) -> String {
    let title = title.trim().replace('_', " ");
    let mut chars = title.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

/// The wikitext of `titles` that exist, by [`title_key`]. One request per 50.
pub async fn page_contents(
    http: &reqwest::Client,
    wiki: &Wiki,
    titles: &[&str],
) -> Result<HashMap<String, PageContent>> {
    let mut pages = HashMap::new();
    for batch in titles.chunks(MAX_TITLES) {
        let titles = batch.join("|");
        let json = api(
            http,
            wiki,
            &[
                ("action", "query"),
                ("prop", "revisions"),
                ("rvprop", "content|timestamp|user"),
                ("rvslots", "main"),
                ("rvlimit", "1"),
                ("redirects", "1"),
                ("titles", titles.as_str()),
            ],
        )
        .await?;
        if json.get("continue").is_some() {
            tracing::warn!("page_contents: the API returned a continuation; some pages may be missing");
        }
        parse_query_pages(&mut pages, &json["query"]);
    }
    Ok(pages)
}

fn parse_query_pages(pages: &mut HashMap<String, PageContent>, query: &serde_json::Value) {
    for page in query["pages"].as_array().into_iter().flatten() {
        let (Some(title), Some(revision)) =
            (page["title"].as_str(), page["revisions"].as_array().and_then(|r| r.first()))
        else {
            continue;
        };
        let text = revision["slots"]["main"]["content"]
            .as_str()
            .or_else(|| revision["content"].as_str())
            .unwrap_or_default()
            .to_string();
        let content = PageContent {
            text,
            timestamp: revision["timestamp"].as_str().unwrap_or_default().to_string(),
            user: revision["user"].as_str().unwrap_or_default().to_string(),
        };
        pages.insert(title_key(title), content);
    }
    // A redirect or a normalised title answers for the title that was asked
    // for, so callers can look pages up by the names they gave. Redirects
    // go first, so a normalised name that is also redirected is found too.
    merge_requested_titles(pages, query);
}

/// Adds the names the API was asked for to `pages`: a redirect or a normalised
/// title gets its target's content.
fn merge_requested_titles(pages: &mut HashMap<String, PageContent>, query: &serde_json::Value) {
    for (key, field) in [("redirects", "from"), ("normalized", "from")] {
        let from = |item: &serde_json::Value| item[field].as_str().map(title_key);
        for item in query[key].as_array().into_iter().flatten() {
            let (Some(from), Some(to)) = (from(item), item["to"].as_str().map(title_key)) else { continue };
            if let Some(content) = pages.get(&to).cloned() {
                pages.entry(from).or_insert(content);
            }
        }
    }
}

/// The wikitext of one page, if it exists.
pub async fn page_content(http: &reqwest::Client, wiki: &Wiki, title: &str) -> Result<Option<PageContent>> {
    Ok(page_contents(http, wiki, &[title]).await?.remove(&title_key(title)))
}

/// Namespace names by ID, from the API's cached site info.
pub fn namespace_names(api: &Api) -> HashMap<i64, String> {
    namespaces(api.get_site_info())
}

fn namespaces(site_info: &serde_json::Value) -> HashMap<i64, String> {
    site_info["query"]["namespaces"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, ns)| {
            let name = ns["*"]
                .as_str()
                .or_else(|| ns["canonical"].as_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("Article");
            Some((ns["id"].as_i64()?, name.to_string()))
        })
        .collect()
}

/// `title` without a leading namespace from `names` (case-insensitive).
///
/// This is the stricter parser from [`wikimisc::title`], replacing the one in
/// [`wikimisc::wiki_api`].
pub fn strip_namespace<'a, S: AsRef<str>>(title: &'a str, names: &[S]) -> Option<&'a str> {
    wikimisc::title::strip_namespace(title, names)
}

/// `(page ID, namespace, database title)` of the pages that exist; the API
/// knows the wiki's namespace names.
pub async fn resolve_pages(http: &reqwest::Client, wiki: &Wiki, titles: &[&str]) -> Result<Vec<(u64, i64, String)>> {
    let mut pages = vec![];
    for batch in titles.chunks(MAX_TITLES) {
        let titles = batch.join("|");
        let json = api(http, wiki, &[("action", "query"), ("titles", titles.as_str())]).await?;
        for page in json["query"]["pages"].as_array().into_iter().flatten() {
            let (Some(id), Some(namespace), Some(title)) =
                (page["pageid"].as_u64(), page["ns"].as_i64(), page["title"].as_str())
            else {
                continue;
            };
            pages.push((id, namespace, database_title(namespace, title)));
        }
    }
    Ok(pages)
}

/// An API title as the database has it: without namespace prefix, with underscores.
pub fn database_title(namespace: i64, title: &str) -> String {
    let title = match namespace {
        0 => title,
        _ => title.split_once(':').map_or(title, |(_, rest)| rest),
    };
    wikimisc::title::to_db_key(title)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_form_timestamps() {
        assert_eq!(mw_timestamp("2026-11-13T12:34:56Z"), "20261113123456");
        assert_eq!(mw_timestamp("20261113123456"), "20261113123456");
        assert_eq!(mw_timestamp_at(DateTime::from_timestamp(0, 0).unwrap()), "19700101000000");
    }

    #[test]
    fn database_titles() {
        assert_eq!(database_title(0, "Star Trek: Voyager"), "Star_Trek:_Voyager");
        assert_eq!(database_title(14, "Kategorie:Leuchtturm in Schottland"), "Leuchtturm_in_Schottland");
    }

    #[test]
    fn api_titles_match_requested_ones() {
        assert_eq!(title_key("File:some_name.jpg"), "File:some name.jpg");
        assert_eq!(title_key(" file:Some name.jpg "), "File:Some name.jpg");
        assert_eq!(title_key("some_name"), "Some name");
    }

    #[test]
    fn file_titles_drop_the_namespace_alias() {
        assert_eq!(file_title("File:Some name.jpg"), "Some_name.jpg");
        assert_eq!(file_title("image:some_name.jpg"), "Some_name.jpg");
        assert_eq!(file_title("Datei:Bild.jpg"), "Datei:Bild.jpg");
        assert_eq!(file_title("plain.jpg"), "Plain.jpg");
    }

    #[test]
    fn missing_pages_are_omitted() {
        let mut pages = HashMap::new();
        let query = serde_json::json!({
            "pages": [
                {
                    "pageid": 0,
                    "ns": 0,
                    "title": "NonExistentPage",
                    "missing": ""
                },
                {
                    "pageid": 123,
                    "ns": 0,
                    "title": "ExistingPage",
                    "revisions": [{"content": "hello world", "timestamp": "2026-01-01T00:00:00Z", "user": "Magnus"}]
                }
            ]
        });
        parse_query_pages(&mut pages, &query);
        assert!(!pages.contains_key(&title_key("NonExistentPage")));
        assert_eq!(pages[&title_key("ExistingPage")].text, "hello world");
    }

    #[test]
    fn redirects_and_normalised_titles_answer_for_the_requested_name() {
        let content = |text: &str| PageContent { text: text.to_string(), ..Default::default() };
        let mut pages = HashMap::from([("Target".to_string(), content("target text"))]);
        let query = serde_json::json!({
            "normalized": [{"from": "some__name", "to": "Some name"}],
            "redirects": [{"from": "Some name", "to": "Target"}],
        });
        merge_requested_titles(&mut pages, &query);
        // The chain input → normalised → redirect must resolve all the way back.
        assert_eq!(pages[&title_key("some__name")].text, "target text");
        assert_eq!(pages[&title_key("Some name")].text, "target text");
    }

    #[test]
    fn namespaces_fall_back_to_the_canonical_name() {
        let site_info = serde_json::json!({
            "query": {"namespaces": {
                "0": {"id": 0, "*": ""},
                "6": {"id": 6, "*": "File", "canonical": "File"},
                "14": {"id": 14, "canonical": "Category"},
            }}
        });
        let names = namespaces(&site_info);
        assert_eq!(names[&0], "Article");
        assert_eq!(names[&6], "File");
        assert_eq!(names[&14], "Category");
    }
}
