//! Wikidata Terminator: items missing a label, description or sitelink in a
//! language, optionally restricted by a SPARQL query.
//!
//! The server-side page replaces the old Vue app; `api.php` keeps the old
//! read API. The daily `terminator-refresh` job rebuilds the precomputed
//! candidate index.

mod builder;
mod query;
mod update;

use crate::oauth::{OAuth, Session, Token};
use crate::state::AppState;
use crate::web::{AppError, Params, is_same_origin, render};
use crate::wiki::{Wiki, percent_encode};
use askama::Template;
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum_extra::extract::PrivateCookieJar;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

pub(crate) use update::refresh;

/// The Terminator's OAuth login, kept under the tool's own path.
const SESSION: Session = Session { name: "terminator_auth", path: "/wikidata-terminator/" };
/// Wikidata's limit for labels and descriptions.
const MAX_TERM_LENGTH: usize = 250;
const DEFAULT_MAX_RESULTS: usize = 50;
const MAX_RESULTS: usize = 500;
/// Deep pagination beyond this is not useful and would scan the replica.
const MAX_OFFSET: usize = 1_000_000;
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

/// The search parameters, from the form or the API.
#[derive(Debug, Default, Deserialize)]
pub struct SearchRequest {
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

/// The page's OAuth control fields, on top of the search parameters.
#[derive(Debug, Deserialize)]
pub struct PageRequest {
    action: Option<String>,
    oauth_verifier: Option<String>,
    #[serde(flatten)]
    search: SearchRequest,
}

/// The JSON API's action, on top of the search parameters.
#[derive(Debug, Deserialize)]
pub struct ApiRequest {
    action: Option<String>,
    #[serde(flatten)]
    search: SearchRequest,
}

/// The one-item editor: the item, term type, language and new value.
#[derive(Debug, Deserialize)]
pub struct EditRequest {
    #[serde(default)]
    item: String,
    #[serde(default)]
    term: String,
    #[serde(default)]
    language: String,
    #[serde(default)]
    value: String,
}

impl SearchRequest {
    fn max_results(&self) -> usize {
        self.max_results
            .as_deref()
            .and_then(|n| n.trim().parse().ok())
            .unwrap_or(DEFAULT_MAX_RESULTS)
            .clamp(1, MAX_RESULTS)
    }

    fn offset(&self) -> usize {
        self.offset.as_deref().and_then(|n| n.trim().parse().ok()).unwrap_or(0).min(MAX_OFFSET)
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
    languages: Vec<String>,
    highlight: bool,
}

impl LabelGroup {
    fn languages_text(&self) -> String {
        self.languages.join(", ")
    }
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
    next_url: Option<String>,
    prev_url: Option<String>,
}

/// One missing term of the one-item editor.
struct EditField {
    language: String,
    value: String,
    /// The item already has this term; the field is shown read-only.
    done: bool,
}

#[derive(Template)]
#[template(path = "tools/wikidata_terminator.html")]
struct Page<'a> {
    title: &'static str,
    request: &'a SearchRequest,
    search_type: &'static str,
    present_type: &'static str,
    sort: &'static str,
    mode: &'static str,
    result_choices: Vec<(usize, bool)>,
    missing_languages: String,
    present_languages: String,
    user: Option<String>,
    login_configured: bool,
    authorize_url: Option<String>,
    edit_fields: Vec<EditField>,
    search: Option<DisplaySearch>,
    error: Option<String>,
}

pub async fn handler(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Params(PageRequest { action, oauth_verifier, search }): Params<PageRequest>,
) -> Result<Response, AppError> {
    let jar = state.cookies(&headers);
    match action.as_deref().unwrap_or_default() {
        "authorize" => return authorize(&state, jar).await,
        "logout" => return Ok((SESSION.without_tokens(jar), Redirect::to(SESSION.path)).into_response()),
        "login_verify" => return login_verify(&state, jar, oauth_verifier.as_deref()).await,
        _ => {}
    }
    let user = logged_in_user(&state, &jar).await;
    let request_token = SESSION.request_token(&jar);
    let authorize_url = match (&user, &request_token, state.uploader_oauth.as_ref()) {
        (None, Some(token), Some(oauth)) => Some(oauth.authorize_url(&token.key)),
        _ => None,
    };
    let missing_languages = search.missing_languages();
    let mut page = Page {
        title: "Wikidata Terminator",
        request: &search,
        search_type: search.search_type().as_str(),
        present_type: search.present_type().as_str(),
        sort: search.sort().as_str(),
        mode: search.mode().as_str(),
        result_choices: [50, 100, 250, 500].map(|n| (n, n == search.max_results())).to_vec(),
        missing_languages: search.languages.clone(),
        present_languages: search.present.clone(),
        user,
        login_configured: state.uploader_oauth.is_some(),
        authorize_url,
        edit_fields: vec![],
        search: None,
        error: None,
    };
    if missing_languages.is_empty() {
        return Ok((jar, render(&page)?.into_response()).into_response());
    }
    let params = search.params();
    match query::run(&state, &params).await {
        Ok(result) => {
            let mut rows = display_rows(&state, &result.results, &params).await;
            if params.mode == Mode::Game
                && let (Some(row), Some(candidate)) = (rows.first_mut(), result.results.first())
            {
                row.detail = item_detail(&state.http, candidate.q, &params).await;
            }
            if params.mode == Mode::Game
                && page.user.is_some()
                && let Some(detail) = rows.first().and_then(|row| row.detail.as_ref())
            {
                page.edit_fields = build_edit_fields(&params, detail);
            }
            let more = params.mode != Mode::Game && result.results.len() >= params.max_results;
            page.search = Some(DisplaySearch {
                rows,
                note: result.note,
                tier: result.tier,
                next_url: more.then(|| page_url(&search, result.offset)),
                prev_url: (params.offset > 0)
                    .then(|| page_url(&search, params.offset.saturating_sub(params.max_results))),
            });
        }
        Err(e) => page.error = Some(public_error(&e)),
    }
    Ok((jar, render(&page)?.into_response()).into_response())
}

/// Starts the OAuth handshake, then shows the approval link and the form for
/// the code the wiki displays (the consumer is registered as out-of-band).
async fn authorize(state: &AppState, jar: PrivateCookieJar) -> Result<Response, AppError> {
    let Some(oauth) = state.uploader_oauth.as_ref() else {
        return Ok(Redirect::to(SESSION.path).into_response());
    };
    let (request_token, _) = oauth.initiate("oob").await?;
    let verify = format!("{}?action=verify", SESSION.path);
    Ok((SESSION.with_request_token(jar, &request_token), Redirect::to(&verify)).into_response())
}

async fn login_verify(state: &AppState, jar: PrivateCookieJar, verifier: Option<&str>) -> Result<Response, AppError> {
    let Some(oauth) = state.uploader_oauth.as_ref() else {
        return Ok(Redirect::to(SESSION.path).into_response());
    };
    let verifier = verifier.unwrap_or_default().trim();
    let Some(request_token) = SESSION.request_token(&jar) else {
        return Ok(Redirect::to(SESSION.path).into_response());
    };
    if verifier.is_empty() {
        return Ok((StatusCode::BAD_REQUEST, "The verification code is missing.").into_response());
    }
    match oauth.access_token(&request_token, verifier).await {
        Ok(access) => Ok((SESSION.with_access_token(jar, &access), Redirect::to(SESSION.path)).into_response()),
        Err(e) => {
            tracing::warn!("Terminator OAuth login failed: {e:#}");
            Ok((StatusCode::BAD_GATEWAY, "The login failed; please try again.").into_response())
        }
    }
}

async fn logged_in_user(state: &AppState, jar: &PrivateCookieJar) -> Option<String> {
    let oauth = state.uploader_oauth.as_ref()?;
    let token = SESSION.access_token(jar)?;
    // Cached per access token, as every page render asks.
    let key = crate::buggregator::sha256_hex(token.key.as_bytes());
    let name = state
        .user_names
        .get_or_fetch(key, async move || {
            let answer = oauth
                .api(&Wiki::wikidata().api_url(), Some(&token), &[("action", "query"), ("meta", "userinfo")])
                .await?;
            Ok::<String, anyhow::Error>(answer["query"]["userinfo"]["name"].as_str().unwrap_or_default().to_string())
        })
        .await
        .ok()?;
    (!name.is_empty()).then(|| name.to_string())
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
            languages,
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

/// One editor field per missing language. A term that the item already has is
/// shown read-only; a missing label starts with the matching sitelink title.
fn build_edit_fields(params: &query::SearchParams, detail: &ItemDetail) -> Vec<EditField> {
    if params.search_type == SearchType::Sites {
        return vec![];
    }
    params
        .missing_languages
        .iter()
        .map(|language| {
            let existing = match params.search_type {
                SearchType::Labels => label_in_language(detail, language),
                SearchType::Descriptions => {
                    detail.descriptions.iter().find(|term| term.language == *language).map(|term| term.value.clone())
                }
                SearchType::Sites => None,
            };
            match existing {
                Some(value) => EditField { language: language.clone(), value, done: true },
                None => {
                    let value = match params.search_type {
                        SearchType::Labels => detail
                            .sitelinks
                            .iter()
                            .find(|link| link.language == *language)
                            .map(|link| link.title.clone())
                            .unwrap_or_default(),
                        _ => String::new(),
                    };
                    EditField { language: language.clone(), value, done: false }
                }
            }
        })
        .collect()
}

fn label_in_language(detail: &ItemDetail, language: &str) -> Option<String> {
    detail
        .labels
        .iter()
        .find(|group| group.languages.iter().any(|code| code == language))
        .map(|group| group.value.clone())
}

/// The inline editor's save endpoint; answers JSON for the page's script.
pub async fn save(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Params(request): Params<EditRequest>,
) -> Json<Value> {
    if !is_same_origin(&headers) {
        return Json(json!({"status": "ERROR", "error": "Requests must come from this site"}));
    }
    let Some(oauth) = state.uploader_oauth.as_ref() else {
        return Json(json!({"status": "ERROR", "error": "Editing is not configured"}));
    };
    let jar = state.cookies(&headers);
    let Some(token) = SESSION.access_token(&jar) else {
        return Json(json!({"status": "ERROR", "error": "Log in to edit"}));
    };
    let edit = match edit_from_request(&request) {
        Ok(edit) => edit,
        Err(error) => return Json(json!({"status": "ERROR", "error": error})),
    };
    match apply_edit(oauth, &token, &edit).await {
        Ok(()) => Json(json!({"status": "OK"})),
        Err(error) => Json(json!({"status": "ERROR", "error": error})),
    }
}

struct Edit {
    item: String,
    term: SearchType,
    language: String,
    value: String,
}

fn edit_from_request(request: &EditRequest) -> Result<Edit, String> {
    let item = request
        .item
        .trim()
        .strip_prefix('Q')
        .and_then(|number| number.parse::<u32>().ok())
        .filter(|number| *number > 0)
        .map(|number| format!("Q{number}"))
        .ok_or_else(|| "Bad item id".to_string())?;
    let term = match request.term.trim() {
        "labels" => SearchType::Labels,
        "descriptions" => SearchType::Descriptions,
        _ => return Err("Only labels and descriptions can be edited here".to_string()),
    };
    let language = request.language.trim().to_lowercase();
    if !builder::valid_language(&language) {
        return Err("Bad language code".to_string());
    }
    let value = request.value.trim();
    if value.is_empty() {
        return Err("The value is empty".to_string());
    }
    if value.chars().count() > MAX_TERM_LENGTH {
        return Err(format!("The value is longer than {MAX_TERM_LENGTH} characters"));
    }
    if value.chars().any(char::is_control) {
        return Err("The value contains control characters".to_string());
    }
    Ok(Edit { item, term, language, value: value.to_string() })
}

async fn apply_edit(oauth: &OAuth, token: &Token, edit: &Edit) -> Result<(), String> {
    let api = Wiki::wikidata().api_url();
    let tokens = oauth.api(&api, Some(token), &[("action", "query"), ("meta", "tokens")]).await.map_err(|e| {
        tracing::warn!("terminator: token request failed: {e:#}");
        "Could not get an edit token".to_string()
    })?;
    let csrf =
        tokens["query"]["tokens"]["csrftoken"].as_str().ok_or_else(|| "Could not get an edit token".to_string())?;
    let action = match edit.term {
        SearchType::Labels => "wbsetlabel",
        SearchType::Descriptions => "wbsetdescription",
        SearchType::Sites => return Err("Sitelinks are edited on Wikidata".to_string()),
    };
    let summary = format!(
        "Added {} {} (Terminator)",
        edit.language,
        if edit.term == SearchType::Labels { "label" } else { "description" }
    );
    let answer = oauth
        .api(
            &api,
            Some(token),
            &[
                ("action", action),
                ("id", &edit.item),
                ("language", &edit.language),
                ("value", &edit.value),
                ("summary", &summary),
                ("token", csrf),
            ],
        )
        .await
        .map_err(|e| {
            tracing::warn!("terminator: edit failed: {e:#}");
            "The edit failed".to_string()
        })?;
    if let Some(error) = answer.get("error") {
        let info = error["info"].as_str().unwrap_or("The edit failed");
        return Err(info.to_string());
    }
    Ok(())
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
    // The API takes 50 ids per call; run those calls concurrently.
    let mut tasks = tokio::task::JoinSet::new();
    for chunk in ids.chunks(50) {
        let ids: Vec<u32> = chunk.to_vec();
        let http = http.clone();
        let languages = languages.clone();
        tasks.spawn(async move {
            let ids: Vec<String> = ids.iter().map(|q| format!("Q{q}")).collect();
            let ids = ids.join("|");
            let json = crate::mediawiki::api(
                &http,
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
            let json = match json {
                Ok(json) => json,
                Err(e) => {
                    tracing::warn!("cannot load entity labels for the Terminator results: {e:#}");
                    return Vec::new();
                }
            };
            json["entities"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(id, entity)| {
                    let q = id.strip_prefix('Q').and_then(|q| q.parse().ok())?;
                    Some((q, (pick_term(&entity["labels"]), pick_term(&entity["descriptions"]))))
                })
                .collect::<Vec<_>>()
        });
    }
    while let Some(result) = tasks.join_next().await {
        match result {
            Ok(entries) => info.extend(entries),
            Err(e) => tracing::warn!("entity label task failed: {e:#}"),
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

fn page_url(request: &SearchRequest, offset: usize) -> String {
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
pub async fn api(
    State(state): State<Arc<AppState>>,
    Params(ApiRequest { action, search }): Params<ApiRequest>,
) -> Json<Value> {
    let out = match action.as_deref().unwrap_or_default() {
        "languages" => match query::languages(&state).await {
            Ok(languages) => {
                let languages: serde_json::Map<String, Value> =
                    languages.iter().map(|(code, name)| (code.clone(), Value::String(name.clone()))).collect();
                json!({"status": "OK", "languages": languages})
            }
            Err(e) => json!({"status": format!("ERROR: {}", public_error(&e))}),
        },
        "run_query" => {
            let mut params = search.params();
            if search.languages.trim().is_empty() {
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
        let request = SearchRequest {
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
    fn search_and_control_fields_come_from_one_request() {
        let request: PageRequest =
            wikimisc::web::params::merge("action=logout&languages=en&present=de&sui=1", b"type=labels").unwrap();
        assert_eq!(request.action.as_deref(), Some("logout"));
        assert_eq!(request.search.languages, "en");
        assert_eq!(request.search.present, "de");
        assert!(request.search.sui);
        assert_eq!(request.search.search_type(), SearchType::Labels);
    }

    #[test]
    fn present_type_can_differ_from_the_missing_type() {
        let mut request = SearchRequest {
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
        assert_eq!(detail.labels[0].languages, ["pt", "de", "en"]);
        assert!(detail.labels[0].highlight);
        assert_eq!(detail.labels[1].value, "Bar");
        assert_eq!(detail.labels[1].languages, ["fr"]);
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
        let request = SearchRequest {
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
            user: Some("Example".into()),
            login_configured: true,
            authorize_url: None,
            edit_fields: vec![EditField { language: "kea".into(), value: "Foo (kea)".into(), done: false }],
            search: Some(DisplaySearch {
                rows: vec![row],
                note: None,
                tier: None,
                next_url: Some("/next".into()),
                prev_url: None,
            }),
            error: None,
        };
        let html = page.render().unwrap();
        assert!(html.contains("lang-list"));
        assert!(html.contains("https://pt.wikipedia.org/wiki/Foo_(pt)"));
        assert!(html.contains("class=\"present\""));
        assert!(html.contains("class=\"term-edit\""));
        assert!(html.contains("class=\"term-save\""));
        assert!(html.contains("class=\"spinner\""));
        assert!(html.contains("class=\"fill\""));
    }

    #[test]
    fn edit_fields_follow_the_missing_languages() {
        let params = search_params(&["kea", "de"], &["pt"]);
        let entity = json!({
            "labels": {"pt": {"value": "Foo"}, "de": {"value": "Bar"}},
            "descriptions": {"pt": {"value": "Portuguese"}},
            "sitelinks": {"keawiki": {"title": "Foo (kea)"}}
        });
        let detail = parse_detail(&entity, &params).unwrap();
        let fields = build_edit_fields(&params, &detail);
        assert_eq!(fields.len(), 2);
        assert_eq!(
            (fields[0].language.as_str(), fields[0].value.as_str(), fields[0].done),
            ("kea", "Foo (kea)", false)
        );
        assert_eq!((fields[1].language.as_str(), fields[1].value.as_str(), fields[1].done), ("de", "Bar", true));
    }

    #[test]
    fn edits_are_validated() {
        let edit = |query: &str| edit_from_request(&serde_urlencoded::from_str(query).unwrap());
        let ok = edit("item=Q42&term=labels&language=kea&value=+Foo+").unwrap();
        assert_eq!(
            (ok.item.as_str(), ok.term, ok.language.as_str(), ok.value.as_str()),
            ("Q42", SearchType::Labels, "kea", "Foo")
        );
        assert!(edit("item=Q0&term=labels&language=kea&value=x").is_err());
        assert!(edit("item=Q42&term=sites&language=kea&value=x").is_err());
        assert!(edit("item=Q42&term=labels&language=e&value=x").is_err());
        assert!(edit("item=Q42&term=labels&language=kea&value=").is_err());
        assert!(edit("item=Q42&term=labels&language=kea&value=a%0Ab").is_err());
        let long = format!("item=Q42&term=labels&language=kea&value={}", "x".repeat(MAX_TERM_LENGTH + 1));
        assert!(edit(&long).is_err());
    }
}
