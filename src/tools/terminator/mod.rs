//! Wikidata Terminator: items missing a label, description or sitelink in a
//! language, optionally restricted by a SPARQL query.
//!
//! The server-side page replaces the old Vue app; `api.php` keeps the old
//! read API. The daily `terminator-refresh` job rebuilds the precomputed
//! candidate index.

mod builder;
mod query;
mod update;

use crate::state::AppState;
use crate::web::{AppError, Params, render};
use crate::wiki::percent_encode;
use askama::Template;
use axum::Json;
use axum::extract::State;
use axum::response::Html;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

pub(crate) use update::refresh;

const DEFAULT_MAX_RESULTS: usize = 50;
const MAX_RESULTS: usize = 500;
const MAX_LANGUAGES: usize = 20;
/// Languages for which labels and descriptions are loaded for display.
const DISPLAY_LANGUAGES: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchType {
    Labels,
    Descriptions,
    Sites,
}

impl SearchType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Labels => "labels",
            Self::Descriptions => "descriptions",
            Self::Sites => "sites",
        }
    }

    fn parse(value: &str) -> Self {
        match value.trim().to_lowercase().as_str() {
            "descriptions" => Self::Descriptions,
            "sites" => Self::Sites,
            _ => Self::Labels,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortField {
    Score,
    Claims,
    Identifiers,
    Sitelinks,
}

impl SortField {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Score => "score",
            Self::Claims => "claims",
            Self::Identifiers => "identifiers",
            Self::Sitelinks => "sitelinks",
        }
    }

    fn parse(value: &str) -> Self {
        match value.trim().to_lowercase().as_str() {
            "claims" => Self::Claims,
            "identifiers" | "ext_ids" => Self::Identifiers,
            "sitelinks" => Self::Sitelinks,
            _ => Self::Score,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Top,
    Game,
}

impl Mode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Game => "game",
        }
    }
}

#[derive(Debug, Deserialize)]
pub struct Request {
    action: Option<String>,
    #[serde(default)]
    r#type: String,
    #[serde(default)]
    languages: String,
    #[serde(default)]
    present: String,
    /// The type checked against the present languages; empty means the same as
    /// `type`, which is what older links and the old UI sent.
    #[serde(default)]
    present_type: String,
    #[serde(default)]
    sparql: String,
    #[serde(default)]
    sort_by: String,
    #[serde(default, deserialize_with = "crate::web::php_bool")]
    sui: bool,
    max_results: Option<String>,
    offset: Option<String>,
    mode: Option<String>,
}

impl Request {
    fn max_results(&self) -> usize {
        self.max_results
            .as_deref()
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or(DEFAULT_MAX_RESULTS)
            .clamp(1, MAX_RESULTS)
    }

    fn offset(&self) -> usize {
        self.offset.as_deref().and_then(|n| n.trim().parse().ok()).unwrap_or(0)
    }

    fn search_type(&self) -> SearchType {
        SearchType::parse(&self.r#type)
    }

    fn sort(&self) -> SortField {
        SortField::parse(&self.sort_by)
    }

    fn mode(&self) -> Mode {
        if self.mode.as_deref().is_some_and(|m| m.trim().eq_ignore_ascii_case("game")) { Mode::Game } else { Mode::Top }
    }

    fn missing_languages(&self) -> Vec<String> {
        parse_languages(&self.languages)
    }

    fn present_languages(&self) -> Vec<String> {
        parse_languages(&self.present)
    }

    fn present_type(&self) -> SearchType {
        if self.present_type.trim().is_empty() { self.search_type() } else { SearchType::parse(&self.present_type) }
    }

    fn params(&self) -> query::SearchParams {
        query::SearchParams {
            search_type: self.search_type(),
            present_type: self.present_type(),
            missing_languages: self.missing_languages(),
            present_languages: self.present_languages(),
            sparql: self.sparql.trim().to_string(),
            sort: self.sort(),
            show_untranslatables: self.sui,
            max_results: self.max_results(),
            offset: self.offset(),
            mode: self.mode(),
        }
    }
}

/// Language codes from a comma-separated list, lowercased, deduplicated and
/// limited in number.
fn parse_languages(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(|language| language.trim().to_lowercase())
        .filter(|language| builder::valid_language(language))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .take(MAX_LANGUAGES)
        .collect()
}

struct DisplayRow {
    qid: String,
    url: String,
    label: String,
    description: String,
    p31: u32,
    p31_id: String,
    p31_url: String,
    p31_label: String,
    claims: i64,
    identifiers: i64,
    sitelinks: i64,
    score: i64,
    /// The item's own terms, for the one-item view.
    detail: Option<ItemDetail>,
}

/// The terms an item already has, to judge a translation before adding it.
struct ItemDetail {
    labels: Vec<LabelGroup>,
    descriptions: Vec<Term>,
    sitelinks: Vec<SiteLink>,
}

struct Term {
    language: String,
    value: String,
    highlight: bool,
}

/// The languages that share one label value.
struct LabelGroup {
    value: String,
    languages: String,
    highlight: bool,
}

struct SiteLink {
    language: String,
    title: String,
    url: String,
    highlight: bool,
}

struct DisplaySearch {
    rows: Vec<DisplayRow>,
    note: Option<String>,
    tier: Option<&'static str>,
    next_url: String,
    prev_url: Option<String>,
}

#[derive(Template)]
#[template(path = "tools/wikidata_terminator.html")]
struct Page<'a> {
    title: &'static str,
    request: &'a Request,
    search_type: &'static str,
    present_type: &'static str,
    sort: &'static str,
    mode: &'static str,
    result_choices: Vec<(usize, bool)>,
    missing_languages: String,
    present_languages: String,
    search: Option<DisplaySearch>,
    error: Option<String>,
}

pub async fn handler(
    State(state): State<Arc<AppState>>,
    Params(request): Params<Request>,
) -> Result<Html<String>, AppError> {
    let missing_languages = request.missing_languages();
    let mut page = Page {
        title: "Wikidata Terminator",
        request: &request,
        search_type: request.search_type().as_str(),
        present_type: request.present_type().as_str(),
        sort: request.sort().as_str(),
        mode: request.mode().as_str(),
        result_choices: [50, 100, 250, 500].map(|n| (n, n == request.max_results())).to_vec(),
        missing_languages: request.languages.clone(),
        present_languages: request.present.clone(),
        search: None,
        error: None,
    };
    if missing_languages.is_empty() {
        return render(&page);
    }
    let params = request.params();
    match query::run(&state, &params).await {
        Ok(search) => {
            let mut rows = display_rows(&state, &search.results, &params).await;
            if params.mode == Mode::Game
                && let (Some(row), Some(candidate)) = (rows.first_mut(), search.results.first())
            {
                row.detail = item_detail(&state.http, candidate.q, &params).await;
            }
            page.search = Some(DisplaySearch {
                rows,
                note: search.note,
                tier: search.tier,
                next_url: page_url(&request, search.offset),
                prev_url: (params.offset > 0)
                    .then(|| page_url(&request, params.offset.saturating_sub(params.max_results))),
            });
        }
        Err(e) => page.error = Some(public_error(&e)),
    }
    render(&page)
}

async fn display_rows(
    state: &AppState,
    candidates: &[query::Candidate],
    params: &query::SearchParams,
) -> Vec<DisplayRow> {
    let mut ids: Vec<u32> = candidates.iter().map(|candidate| candidate.q).collect();
    ids.extend(candidates.iter().filter(|candidate| candidate.p31 > 0).map(|candidate| candidate.p31));
    ids.sort_unstable();
    ids.dedup();
    let mut display_languages = vec!["en".to_string()];
    display_languages.extend(params.missing_languages.iter().take(MAX_LANGUAGES).cloned());
    display_languages.extend(params.present_languages.iter().take(MAX_LANGUAGES).cloned());
    display_languages.sort();
    display_languages.dedup();
    display_languages.truncate(DISPLAY_LANGUAGES);
    let entities = entity_info(&state.http, &ids, &display_languages).await;

    candidates
        .iter()
        .map(|candidate| {
            let (label, description) = entities.get(&candidate.q).cloned().unwrap_or_default();
            let (p31_label, _) = entities.get(&candidate.p31).cloned().unwrap_or_default();
            DisplayRow {
                qid: format!("Q{}", candidate.q),
                url: format!("https://www.wikidata.org/wiki/Q{}", candidate.q),
                label: label.unwrap_or_else(|| format!("Q{}", candidate.q)),
                description: description.unwrap_or_default(),
                p31: candidate.p31,
                p31_id: if candidate.p31 > 0 { format!("Q{}", candidate.p31) } else { String::new() },
                p31_url: format!("https://www.wikidata.org/wiki/Q{}", candidate.p31),
                p31_label: p31_label.unwrap_or_default(),
                claims: candidate.claims,
                identifiers: candidate.identifiers,
                sitelinks: candidate.sitelinks,
                score: candidate.score,
                detail: None,
            }
        })
        .collect()
}

/// The labels, descriptions and sitelinks of one item, with the languages the
/// user asked about first and highlighted. Only the game mode has one item, so
/// this stays one small API call.
async fn item_detail(http: &reqwest::Client, q: u32, params: &query::SearchParams) -> Option<ItemDetail> {
    let id = format!("Q{q}");
    let json = crate::mediawiki::api(
        http,
        &crate::wiki::Wiki::wikidata(),
        &[("action", "wbgetentities"), ("ids", id.as_str()), ("props", "labels|descriptions|sitelinks")],
    )
    .await
    .map_err(|e| tracing::warn!("cannot load the Terminator item {id}: {e:#}"))
    .ok()?;
    parse_detail(&json["entities"][&id], params)
}

fn parse_detail(entity: &Value, params: &query::SearchParams) -> Option<ItemDetail> {
    if entity.get("missing").is_some() || entity.is_null() {
        return None;
    }

    let mut by_value: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (language, term) in entity["labels"].as_object().into_iter().flatten() {
        if let Some(value) = term["value"].as_str() {
            by_value.entry(value.to_string()).or_default().push(language.clone());
        }
    }
    let mut groups: Vec<(String, Vec<String>)> = by_value.into_iter().collect();
    for (_, languages) in &mut groups {
        sort_languages(languages, params);
    }
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    let labels = groups
        .into_iter()
        .map(|(value, languages)| LabelGroup {
            highlight: languages.iter().any(|language| is_present(language, params)),
            languages: languages.join(", "),
            value,
        })
        .collect();

    let mut descriptions: Vec<Term> = entity["descriptions"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(language, term)| {
            Some(Term {
                language: language.clone(),
                value: term["value"].as_str()?.to_string(),
                highlight: is_present(language, params),
            })
        })
        .collect();
    descriptions.sort_by(|a, b| language_order(&a.language, &b.language, params));

    let mut sitelinks: Vec<SiteLink> = entity["sitelinks"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(site, link)| {
            let title = link["title"].as_str()?;
            let language = sitelink_language(site);
            Some(SiteLink {
                highlight: is_present(&language, params),
                url: crate::wiki::Wiki::from_dbname(site).map(|wiki| wiki.page_url(title)).unwrap_or_default(),
                language,
                title: title.to_string(),
            })
        })
        .collect();
    sitelinks.sort_by(|a, b| language_order(&a.language, &b.language, params));

    Some(ItemDetail { labels, descriptions, sitelinks })
}

fn is_present(language: &str, params: &query::SearchParams) -> bool {
    params.present_languages.iter().any(|present| present == language)
}

fn language_order(a: &str, b: &str, params: &query::SearchParams) -> std::cmp::Ordering {
    language_rank(a, params).cmp(&language_rank(b, params)).then_with(|| a.cmp(b))
}

/// Present languages first, then the missing ones, then the rest.
fn language_rank(language: &str, params: &query::SearchParams) -> u8 {
    if is_present(language, params) {
        0
    } else if params.missing_languages.iter().any(|missing| missing == language) {
        1
    } else {
        2
    }
}

fn sort_languages(languages: &mut [String], params: &query::SearchParams) {
    languages.sort_by(|a, b| language_order(a, b, params));
}

/// The language of a sitelink site id: `enwiki` → `en`, `enwikisource` → `en`.
fn sitelink_language(site: &str) -> String {
    const PROJECTS: &[&str] =
        &["wiktionary", "wikisource", "wikiquote", "wikibooks", "wikinews", "wikivoyage", "wikiversity", "wikimedia"];
    match PROJECTS.iter().find_map(|project| site.strip_suffix(project).map(|language| (*project, language))) {
        Some((_, language)) => language.to_string(),
        None => builder::wikipedia_language(site),
    }
}

/// Labels and descriptions for `ids`, in the requested languages.
async fn entity_info(
    http: &reqwest::Client,
    ids: &[u32],
    languages: &[String],
) -> HashMap<u32, (Option<String>, Option<String>)> {
    let mut info = HashMap::new();
    if ids.is_empty() {
        return info;
    }
    let languages = languages.join("|");
    for chunk in ids.chunks(50) {
        let ids: Vec<String> = chunk.iter().map(|q| format!("Q{q}")).collect();
        let ids = ids.join("|");
        let json = crate::mediawiki::api(
            http,
            &crate::wiki::Wiki::wikidata(),
            &[
                ("action", "wbgetentities"),
                ("ids", ids.as_str()),
                ("props", "labels|descriptions"),
                ("languages", languages.as_str()),
                ("languagefallback", "1"),
            ],
        )
        .await;
        let Ok(json) = json else {
            tracing::warn!("cannot load entity labels for the Terminator results");
            continue;
        };
        for (id, entity) in json["entities"].as_object().into_iter().flatten() {
            let Some(q) = id.strip_prefix('Q').and_then(|q| q.parse().ok()) else { continue };
            let label = pick_term(&entity["labels"]);
            let description = pick_term(&entity["descriptions"]);
            info.insert(q, (label, description));
        }
    }
    info
}

fn pick_term(terms: &Value) -> Option<String> {
    let terms = terms.as_object()?;
    terms
        .get("en")
        .and_then(|term| term["value"].as_str())
        .or_else(|| terms.values().find_map(|term| term["value"].as_str()))
        .map(str::to_string)
}

fn public_error(error: &AppError) -> String {
    match error {
        AppError::BadRequest(message) => message.clone(),
        _ => "The search failed. Please try again later.".to_string(),
    }
}

fn page_url(request: &Request, offset: usize) -> String {
    let mut url = format!(
        "/wikidata-terminator/?type={}&present_type={}&languages={}&present={}&sort_by={}&sui={}&max_results={}&offset={}&mode={}",
        percent_encode(request.search_type().as_str()),
        percent_encode(request.present_type().as_str()),
        percent_encode(&request.languages),
        percent_encode(&request.present),
        percent_encode(request.sort().as_str()),
        u8::from(request.sui),
        request.max_results(),
        offset,
        percent_encode(request.mode().as_str())
    );
    if !request.sparql.trim().is_empty() {
        url.push_str("&sparql=");
        url.push_str(&percent_encode(&request.sparql));
    }
    url
}

/// `api.php`: `action=languages` and `action=run_query`, as the old Vue app
/// and any outside callers use them.
pub async fn api(State(state): State<Arc<AppState>>, Params(request): Params<Request>) -> Json<Value> {
    let out = match request.action.as_deref().unwrap_or_default() {
        "languages" => match query::languages(&state).await {
            Ok(languages) => {
                let languages: serde_json::Map<String, Value> =
                    languages.into_iter().map(|(code, name)| (code, Value::String(name))).collect();
                json!({"status": "OK", "languages": languages})
            }
            Err(e) => json!({"status": format!("ERROR: {}", public_error(&e))}),
        },
        "run_query" => {
            let mut params = request.params();
            if request.languages.trim().is_empty() {
                params.missing_languages = vec!["en".to_string()];
            }
            match query::run(&state, &params).await {
                Ok(search) => {
                    let mut value = json!({
                        "status": "OK",
                        "results": search.results,
                        "offset": search.offset,
                        "mode": search.mode.as_str(),
                    });
                    if let Some(tier) = search.tier {
                        value["tier"] = Value::String(tier.to_string());
                    }
                    if let Some(note) = search.note {
                        value["note"] = Value::String(note);
                    }
                    value
                }
                Err(e) => json!({"status": format!("ERROR: {}", public_error(&e))}),
            }
        }
        action => json!({"status": format!("ERROR: bad action '{action}'")}),
    };
    Json(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_are_clean_and_limited() {
        assert_eq!(parse_languages(" EN, de ,bad!,en "), vec!["de", "en"]);
        let many: String = (0..30).map(|i| format!("l{i},")).collect();
        assert_eq!(parse_languages(&many).len(), MAX_LANGUAGES);
    }

    #[test]
    fn sort_and_type_aliases() {
        assert_eq!(SortField::parse("ext_ids"), SortField::Identifiers);
        assert_eq!(SortField::parse("nonsense"), SortField::Score);
        assert_eq!(SearchType::parse("sites"), SearchType::Sites);
        assert_eq!(SearchType::parse("nonsense"), SearchType::Labels);
    }

    #[test]
    fn parameters_have_the_old_defaults() {
        let request = Request {
            action: None,
            r#type: String::new(),
            languages: "en".into(),
            present: String::new(),
            present_type: String::new(),
            sparql: String::new(),
            sort_by: String::new(),
            sui: false,
            max_results: Some("1000".into()),
            offset: Some("-1".into()),
            mode: Some("GAME".into()),
        };
        assert_eq!(request.max_results(), MAX_RESULTS);
        assert_eq!(request.offset(), 0);
        assert_eq!(request.mode(), Mode::Game);
        assert_eq!(request.search_type(), SearchType::Labels);
        assert_eq!(request.present_type(), SearchType::Labels, "empty means the same type");
    }

    #[test]
    fn present_type_can_differ_from_the_missing_type() {
        let mut request = Request {
            action: None,
            r#type: "labels".into(),
            present: "pt".into(),
            present_type: String::new(),
            languages: "kea".into(),
            sparql: String::new(),
            sort_by: String::new(),
            sui: false,
            max_results: None,
            offset: None,
            mode: None,
        };
        assert_eq!(request.present_type(), SearchType::Labels);
        request.present_type = "sites".into();
        assert_eq!(request.present_type(), SearchType::Sites);
        request.present_type = "nonsense".into();
        assert_eq!(request.present_type(), SearchType::Labels, "an unknown type falls back to labels");
    }

    fn search_params(missing: &[&str], present: &[&str]) -> query::SearchParams {
        query::SearchParams {
            search_type: SearchType::Labels,
            present_type: SearchType::Labels,
            missing_languages: missing.iter().map(|language| (*language).to_string()).collect(),
            present_languages: present.iter().map(|language| (*language).to_string()).collect(),
            sparql: String::new(),
            sort: SortField::Score,
            show_untranslatables: false,
            max_results: 50,
            offset: 0,
            mode: Mode::Game,
        }
    }

    #[test]
    fn sitelink_languages_strip_the_project() {
        assert_eq!(sitelink_language("enwiki"), "en");
        assert_eq!(sitelink_language("enwikisource"), "en");
        assert_eq!(sitelink_language("commonswiki"), "commons");
        assert_eq!(sitelink_language("specieswiki"), "species");
        assert_eq!(sitelink_language("be_x_oldwiki"), "be-tarask");
        assert_eq!(sitelink_language("nowiki"), "nb");
    }

    #[test]
    fn item_terms_put_the_requested_languages_first() {
        let params = search_params(&["kea"], &["pt"]);
        let entity = json!({
            "labels": {
                "en": {"value": "Foo"},
                "pt": {"value": "Foo"},
                "de": {"value": "Foo"},
                "fr": {"value": "Bar"}
            },
            "descriptions": {
                "en": {"value": "English"},
                "pt": {"value": "Portuguese"},
                "de": {"value": "German"}
            },
            "sitelinks": {
                "enwiki": {"title": "Foo"},
                "ptwiki": {"title": "Foo (pt)"},
                "dewiki": {"title": "Foo (de)"}
            }
        });
        let detail = parse_detail(&entity, &params).unwrap();

        // One label value, the languages that share it, present language first.
        assert_eq!(detail.labels[0].value, "Foo");
        assert_eq!(detail.labels[0].languages, "pt, de, en");
        assert!(detail.labels[0].highlight);
        assert_eq!(detail.labels[1].value, "Bar");
        assert_eq!(detail.labels[1].languages, "fr");
        assert!(!detail.labels[1].highlight);

        assert_eq!(detail.descriptions[0].language, "pt");
        assert!(detail.descriptions[0].highlight);
        assert_eq!(detail.descriptions[1].language, "de");

        assert_eq!(detail.sitelinks[0].language, "pt");
        assert!(detail.sitelinks[0].highlight);
        assert!(detail.sitelinks[0].url.contains("pt.wikipedia.org"));
        assert_eq!(detail.sitelinks[1].language, "de");
    }

    #[test]
    fn a_missing_item_has_no_detail() {
        assert!(parse_detail(&json!({"missing": ""}), &search_params(&["en"], &[])).is_none());
    }

    #[test]
    fn game_view_renders_the_language_lists() {
        let params = search_params(&["kea"], &["pt"]);
        let entity = json!({
            "labels": {"pt": {"value": "Foo"}, "de": {"value": "Foo"}},
            "descriptions": {"pt": {"value": "Portuguese"}},
            "sitelinks": {"ptwiki": {"title": "Foo (pt)"}}
        });
        let row = DisplayRow {
            qid: "Q1".into(),
            url: "https://www.wikidata.org/wiki/Q1".into(),
            label: "Foo".into(),
            description: "Portuguese".into(),
            p31: 5,
            p31_id: "Q5".into(),
            p31_url: "https://www.wikidata.org/wiki/Q5".into(),
            p31_label: "human".into(),
            claims: 1,
            identifiers: 2,
            sitelinks: 3,
            score: 2,
            detail: parse_detail(&entity, &params),
        };
        let request = Request {
            action: None,
            r#type: "labels".into(),
            languages: "kea".into(),
            present: "pt".into(),
            present_type: "labels".into(),
            sparql: String::new(),
            sort_by: String::new(),
            sui: false,
            max_results: None,
            offset: None,
            mode: Some("game".into()),
        };
        let page = Page {
            title: "Wikidata Terminator",
            request: &request,
            search_type: "labels",
            present_type: "labels",
            sort: "score",
            mode: "game",
            result_choices: vec![(50, true)],
            missing_languages: "kea".into(),
            present_languages: "pt".into(),
            search: Some(DisplaySearch {
                rows: vec![row],
                note: None,
                tier: None,
                next_url: "/next".into(),
                prev_url: None,
            }),
            error: None,
        };
        let html = page.render().unwrap();
        assert!(html.contains("lang-list"));
        assert!(html.contains("https://pt.wikipedia.org/wiki/Foo_(pt)"));
        assert!(html.contains("class=\"present\""));
    }
}
