//! Cached, rendered configuration pages that `cas` and `isin` fill in: a page
//! on the user's wiki, rendered to HTML, which rarely changes. The HTML is
//! wiki-editable, so [`sanitize`] it before rendering it on this origin.

use crate::cache::TimedMap;
use crate::mediawiki;
use crate::state::AppState;
use crate::web::AppError;
use crate::wiki::Wiki;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

/// Per wiki and page title: it rarely changes, and was the one request each
/// view made.
static PAGES: TimedMap<String, Option<String>> = TimedMap::new(Duration::from_secs(600), 1000);

/// The rendered HTML of `page` on `wiki`; `None` if there is no such page.
/// Wiki-editable, so pass it through [`sanitize`] before rendering it.
pub(super) async fn cached(state: &AppState, wiki: &Wiki, page: &str) -> Result<Arc<Option<String>>, AppError> {
    let key = format!("{}|{page}", wiki.host());
    Ok(PAGES.get_or_fetch(key, async || mediawiki::page_html(&state.http, wiki, page).await).await?)
}

/// Sanitises `html` on a blocking thread, so a large wiki-edited page does
/// not stall the async workers.
pub(super) async fn sanitize_async(html: String) -> Result<String, AppError> {
    wikimisc::blocking::run(move || sanitize(&html))
        .await
        .ok_or_else(|| AppError::Internal("sanitising the config page failed".into()))
}

/// What a config page may contribute: text structure, headings, lists, tables
/// and http(s) links, but no styles, scripts, forms, images or event handlers.
pub(super) fn sanitize(html: &str) -> String {
    let mut builder = ammonia::Builder::default();
    builder
        .tags(HashSet::from([
            "a",
            "abbr",
            "b",
            "blockquote",
            "br",
            "caption",
            "center",
            "cite",
            "code",
            "col",
            "colgroup",
            "dd",
            "del",
            "div",
            "dl",
            "dt",
            "em",
            "h1",
            "h2",
            "h3",
            "h4",
            "h5",
            "h6",
            "hr",
            "i",
            "ins",
            "kbd",
            "li",
            "ol",
            "p",
            "pre",
            "q",
            "s",
            "samp",
            "small",
            "span",
            "strike",
            "strong",
            "sub",
            "sup",
            "table",
            "tbody",
            "td",
            "tfoot",
            "th",
            "thead",
            "tr",
            "u",
            "ul",
            "var",
        ]))
        .tag_attributes(HashMap::from([
            ("a", HashSet::from(["href", "title"])),
            ("abbr", HashSet::from(["title"])),
            ("td", HashSet::from(["colspan", "rowspan"])),
            ("th", HashSet::from(["colspan", "rowspan", "scope"])),
        ]))
        .generic_attributes(HashSet::new())
        .url_schemes(HashSet::from(["http", "https"]))
        .clean_content_tags(HashSet::from(["script", "style", "iframe", "object", "embed", "noscript", "template"]))
        .link_rel(Some("nofollow noopener noreferrer"));
    builder.clean(html).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_safe_markup_survives() {
        let html = r#"<h2 onclick="x()">Links</h2>
            <div style="position:fixed" class="overlay">
              <a href="https://example.org" onmouseover="y()">ok</a>
              <a href="javascript:alert(1)">bad</a>
              <script>alert(1)</script>
              <img src="https://evil.example/x">
              <form action="/x"><input></form>
            </div>"#;
        let clean = sanitize(html);
        assert!(clean.contains("<h2>Links</h2>"), "{clean}");
        assert!(clean.contains(r#"<a href="https://example.org""#), "{clean}");
        assert!(clean.contains(r#"rel="nofollow noopener noreferrer""#), "{clean}");
        for bad in ["onclick", "onmouseover", "style=", "class=", "<script", "alert(", "<img", "<form", "javascript:"] {
            assert!(!clean.contains(bad), "{bad:?} in {clean}");
        }
    }
}
