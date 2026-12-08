//! Cached, rendered configuration pages that `cas` and `isin` fill in: a page
//! on the user's wiki, rendered to HTML, which rarely changes.

use crate::cache::TimedMap;
use crate::mediawiki;
use crate::state::AppState;
use crate::web::AppError;
use crate::wiki::Wiki;
use std::sync::Arc;
use std::time::Duration;

/// Per wiki and page title: it rarely changes, and was the one request each
/// view made.
static PAGES: TimedMap<String, Option<String>> = TimedMap::new(Duration::from_secs(600), 1000);

/// The rendered HTML of `page` on `wiki`; `None` if there is no such page.
pub(super) async fn cached(state: &AppState, wiki: &Wiki, page: &str) -> Result<Arc<Option<String>>, AppError> {
    let key = format!("{}|{page}", wiki.host());
    Ok(PAGES.get_or_fetch(key, async || mediawiki::page_html(&state.http, wiki, page).await).await?)
}
