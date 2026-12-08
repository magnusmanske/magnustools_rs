# Recommendations

Code review from 2026-12-08. Clippy (`--all-targets`) is clean. Purely cosmetic issues are left out.
Each section is roughly sorted by impact, most important first. Line numbers refer to commit `6c793f1`.

## P1 — Security and unbounded public requests

### Security
- **Wiki-editable HTML rendered with `|safe`**:
  - `templator.rs:265-273` + `templates/tools/templator.html:27`: field descriptions from Meta are parsed together and split at `TEMPLATORSPLIT`. An unclosed tag in one description bleeds into the rest of the page. Fix: parse each description on its own, and strip `<style>`.
  - `cas.rs` / `isin.rs`: the config page is a user subpage, which anyone can create on wikis where it doesn't exist yet. Its rendered HTML then appears on the toolforge origin, which enables phishing-style content. Consider extracting only the links.
  - `wiki_todo.rs:959-981` (`push_tag`): tags are not balanced. An unclosed `<b>`/`<a>` in the Meta config affects the rest of the page, and a rejected `<a href=javascript:…>` still emits `</a>`. Fix: keep a small open-tag stack.
- `src/tools/logger.rs:62-105`: the public, CORS-`*` endpoint creates `logging_tools` rows for any tool name, so the table can be grown without limit. Fix: accept known tools only.

### Unbounded work per public request
- `uploader_distribution.rs:71,79`: uncapped `select_in`/`pages_in_tree` truncate only after loading everything. Fix: use `some_pages_in_tree(.., Some(MAX + 1))`, as `usualsuspects.rs:197` and `redirector.rs:118` already do.

## P2 — Correctness bugs

### Buggregator
- `api.rs:33-35`: if `buggregator_oauth` is `None`, *every* action fails, including read-only ones (`get_issues`, `dashboard`, …). Fix: require OAuth only for login and editor actions.
- `update/wiki.rs:38-40`: `Wiki::from_dbname(..)?` and `page_wikitext(..).await?` abort the whole hourly sync on a single bad page. Fix: warn and `continue`, as forge and phabricator already do.
- `update/forge.rs:203-205, 308-316`: issues that already exist (matched by URL) never get `ensure_mapping`. Rows without a `git_issue` mapping (legacy imports, see `dedupe.rs`) are therefore never auto-closed.
- `update/forge.rs:188, 279-283`, `update/phabricator.rs:177-178`: status is written directly, bypassing `issues::set_status`, so changes aren't logged. A manual CLOSED on an issue that is still open upstream is reopened every hour. Fix: go through `set_status`, and only when the status actually changes.
- `dashboard/ingest.rs:43-70, 156-165`: a push does many writes with no transaction, and the series `INSERT` isn't idempotent. Two replicas pushing a new series at the same time cause a 500 after partial writes. The revive step (90-98) also runs before the gap check, so a push rejected with 429 can still revive a dead instance. Fix: wrap the push in a transaction, use `ON DUPLICATE KEY UPDATE id=LAST_INSERT_ID(id)`, and run the gap check first.
- `dashboard/ingest.rs:178`: `INSERT IGNORE` hides every error, not just duplicate keys. Fix: use `ON DUPLICATE KEY UPDATE`.
- `api.rs:76, 128-129`: `new_tool_id=abc` parses to 0, which means "remove tool". Fix: parse to `Option<u64>`, and return 400 for garbage.
- `update/wiki.rs:79-84`: SECTIONS issues are keyed by `(label, page)` under a case-insensitive collation. Two sections with the same heading on one page overwrite each other's issue on every run.
- `update/mod.rs:383`: `\b{name}\b` never matches tool names that start or end with punctuation (e.g. `what else?`).
- `toolinfo.rs:77-80, 97`: the collision fallback name isn't sanitised or re-checked for uniqueness, and `url` doesn't go through `safe_url`.
- No code path closes wiki issues whose section was archived or removed, so they stay OPEN forever. This needs a decision on the intended behaviour.

### Tools
- `not_in_the_other_language.rs:460`: `["language", "en", "mul"]` looks up the *literal* key `"language"`, so labels in the wiki's own language are never shown.
- `filedupes.rs:466`: `edittime` is the ISO timestamp from `page_contents`, but `wpEdittime` needs `YYYYMMDDHHMMSS`, which can produce false edit conflicts. `start_time()` (551-553) sets `wpStarttime` 12 h in the future, which hides later deletions. Fix: shared `mw_timestamp()` / `now_mw()` helpers in `mediawiki.rs`. `add_information.rs:201` and `usualsuspects.rs:451` convert by hand.
- `talkcatintersect.rs:86-88`: `ORDER BY … LIMIT` is applied per 5,000-title chunk inside `select_in`. The page can then show up to 4×limit rows, not globally sorted. Fix: sort and truncate after `select_in`.
- **Category input parsing differs between tools**: `deep_insight`, `deep_out_of_sight`, `herding_sheep` and `can_i_haz_files` strip nothing, and rely on a case-sensitive `trim_start_matches("Category:")`. `Kategorie:Foo` on de.wikipedia (the deep_* default) finds nothing. Fix: one `category_db_title(input, &api)` helper based on `interwiki::db_title_without_namespace`, used everywhere.
- `html2wiki.rs:67-69`: `<tr(.*?)>` / `<th(.*?)>` lack a word boundary, so `<thead>` becomes a header cell `! ead |` and `<track>` becomes a row. Fix: use `<tr\b([^>]*)>`, and drop `</?(thead|tbody|tfoot)>`.
- `authority_control.rs:51, 62-63`: the CQL `local.names = {key}` isn't quoted, so multi-word names break. There is no `error_for_status()`, so VIAF errors come back as 200.
- `add_information.rs:186, 200`: `imageinfo[0].user` is the *latest* uploader, so re-uploaders are named as `{{self}}` author.
- `multidesc.rs:505-516` (`normalize_image`) and `wiki2playlist.rs:106, 147` don't uppercase the first letter, so lookups for `foo.jpg` miss.
- `multidesc.rs:96`: the hand-written JS string escaping misses `\r` and U+2028, which produce a syntax error. Fix: `serde_json::to_string(&page.output)`.
- `catnap.rs:140-145`: the ignore list isn't normalised (`living people` vs `Living_people`, `Category:` prefix kept). Line 153 `let _ = page_index;` is dead code.
- `commonsapi.rs:699-705`: a hand-written XML escape that doesn't strip XML-invalid control characters, so the output can be malformed. Use `wikimisc::escape::xml` (and strip control characters).
- `not_in_the_other_language.rs:408`: PagePile output is cut at `MAX_OUTPUT` silently.
- `oauth_uploader.rs:314`: `upload_name` keeps `?query` / `#fragment` from the source URL in the file name.
- `wiki_todo.rs:216-231`: counts capped at 500 (external links, images, …) are shown as exact numbers. Use `count_item_with_more` for all of them.
- `wiki_todo.rs:151-162`: in random mode, a `BadRequest` from `analyze` (e.g. the page was deleted in between) aborts the loop instead of trying the next title.
- `terminator/mod.rs:345`: "Next" is always shown, even when results < `max_results` and in game mode.
- `mediawiki.rs:38-54` (`page_contents`): ignores `continue`. If the result size limit is hit, the later pages are silently treated as missing. Fix: follow `continue`, or at least warn.

### Core / jobs
- `src/main.rs:44-66`: the restart `failures` counter is never reset, so 5 transient errors spread over weeks end the process. Fix: count failures within a time window.
- `src/jobs/mod.rs:76`: a ToolsDB connection is opened for every job, including ones that don't use it (`MostWanted`, `TerminatorRefresh`, `BuggregatorUpdate`). Those jobs fail when ToolsDB is down, and long jobs hold an idle connection. `DashboardAlerts` and `Monitor` open a second connection anyway.
- `terminator/update.rs:253-291`: nothing prevents two refresh runs at once. The second run's `DROP TABLE top_candidates_build` wipes the first one's table. Fix: `GET_LOCK('terminator_refresh', 0)`.

## P3 — Performance

### Algorithmic / N+1
- `deep_out_of_sight.rs:250-261`: for each category, all hits are scanned (up to 50k × 10k comparisons). Fix: group the hits in a `HashMap` while building them.
- `herding_sheep.rs:114-117`: `per_user` is a linear search for every edit. Use a `HashMap`.
- `file_siblings.rs:238-244`: 2 queries per category, up to 200 categories, so up to 400 round trips. Fix: batch with `UNION ALL`, or lower `MAX_CATEGORIES`.
- `commonsapi.rs:95-101, 193-251`: 1 `imageinfo` request + 1 `wbgetentities` request per image (up to 50 each). Both APIs accept 50 titles or ids per call.
- `terminator/mod.rs:692-728` (`entity_info`): up to 20 sequential `wbgetentities` calls, and the warning drops the error.
- `terminator/query.rs:108, 115`: `SHOW TABLES LIKE` and a probe `SELECT 1` before every query. Fix: run the query, and map MySQL error 1146 to the note.
- `buggregator/update/mod.rs:360-410` (`ToolMatcher::find`): one regex per tool for each text. Fix: a single `RegexSet` or Aho-Corasick pass.
- `buggregator/usage.rs:116-122`: `last_used` groups by the joined `lt.name`, which prevents an index loose scan. Fix: group by `logging_tool_id` instead.
- `buggregator/update/webstatus.rs:78-80`: one `UPDATE` per tool. Use a single `WHERE id IN (…)`.
- `wp_data_url.rs:62-64`: `html.replace` once per image on a string that can approach 30 MB. Fix: one `replace_all` with a lookup map.

### Repeated work that should be cached or skipped
- `terminator/mod.rs:299, 386-394`: every page render makes an OAuth `userinfo` call. Fix: store the username in the private cookie at login.
- `terminator/query.rs:141-156`: with `present` set, each request (game mode and every Next/Prev page included) loads 5,000 rows and runs 5 WDQS queries, with retries and backoff of up to minutes. Fix: sample before the check in game mode, cache per parameter set, and use fewer retries for interactive requests.
- `wiki_todo.rs:140, 190-195`: the Meta config is fetched and parsed, and its regex compiled, on every request. Cache it per language (`TimedMap`), as spacer and commonsapi do.
- `makeref.rs:284-302` / `templator.rs:175-191`: same problem. A shared cached `meta_config(prefix, lang)` fixes both, and removes the duplication.
- `dnb_ratios.rs:56-72`, `dnb_wikisource.rs:63-65`: expensive, parameterless pages that aren't cached. `dnb_link_finder` already caches with `TimedCache`; do the same here, and cap `dnb_wikisource`'s groups (211-212).
- `most_wanted.rs:131, 264-293`: every view reads the entire `.links.red` file just to count it. Cache `(mtime, total)`, or have the job write the count.
- `oauth_uploader.rs:126`: `user.check()` runs again after the action already called it.
- `buggregator/update/wiki.rs:105-108, 179-224`: every section of every talk page is rewritten hourly, even when nothing changed. Skip it when the stored wikitext is unchanged.
- `buggregator/update/phabricator.rs:53-54`: every stored task, closed ones included, is refetched every 3 hours, and that grows without limit. Fix: refetch open tasks plus the ones in the recent feed.
- `buggregator/dashboard/ingest.rs:68, 217-237`: `infer_ends` runs on every push, although the hourly maintenance already does this.
- `random_out_of_sight.rs:93-100`: `ORDER BY RAND()` over the full set on every request.
- `public/buggregator/*.js`: every API call hits `./api.php` and pays a 308 redirect. Call `./api/` directly; keep the OAuth callback on `api.php`.

### Sequential I/O that should be concurrent (bounded)
- `forest4trees.rs:90-108` (up to 60 wikis, can hit the 300 s timeout), `multidesc.rs:189-207` (up to 100 calls), `deep_out_of_sight.rs:240-248` (up to 100 calls), `wiki2playlist` imageinfo batches.
- `new_page_linker.rs:73-82` has the opposite problem: up to 200 concurrent requests to one wiki.
- `missingtopics.rs:318-322, 489-497`: `template_links_of` ignores `QUERY_BUDGET`.
- `wiki_todo.rs` random mode: up to about 70 upstream calls per request. Draw all random titles in one call, and lower `MAX_LINKS`.

## P4 — DRY and maintainability

### Shared helpers that would remove most duplication
1. **Numeric parameters**: `opt.as_deref().and_then(|s| s.trim().parse().ok()).unwrap_or(D).clamp(..)` appears about 27 times across about 21 tool files, plus local helpers (`missingtopics::number`, `random_out_of_sight::number`, `Request::number` in two files, `parse_start` / `parse_limit` / `parse_depth`, …). Fix: one `web::params::bounded(opt, default, range)` helper, or a serde `deserialize_with`. This would also fix the overflow and huge-offset issues above in one place.
2. **Checkbox parameters**: the `php_bool` logic is rewritten by hand in `add_information`, `artniw`, `file_siblings` (`flag()`), `newpages` (3×), `shortpages` and `missingtopics`. Use `#[serde(deserialize_with = "php_bool")]` with `bool` fields.
3. **Wiki selection**: `Wiki::new(&request.language, &request.project)` is repeated in many tools, and `wiki_and_project`, `effective_project` and `interwiki::project` normalise it differently. Fix: a `#[serde(flatten)] WikiChoice` with `.wiki()`.
4. **Category and file titles**: the `category_db_title` helper from P2. `file_siblings::file_title` and `filedupes::normalize_file` are identical, and the lists of File namespace aliases differ between `add_information`, `commonsapi`, `icommons` and `wiki2playlist`.
5. **Bounded concurrency** is written three different ways (an `in_flight` loop in `map2wp.rs:228-258`, a `JoinSet` per chunk in `metronom.rs` and `wp_data_url.rs`, and none at all in `new_page_linker`). Add one helper (`futures::stream::buffer_unordered`, which needs the `futures` crate, or `JoinSet` + `Semaphore`) and use it for the P3 concurrency items.
6. **MediaWiki timestamps**: `mw_timestamp()` / `now_mw()` (see the filedupes item in P2).

### Near-duplicate modules
- `newpages.rs` and `shortpages.rs`: same request fields, namespace parsing, `namespace_condition` SQL and pager URL builder. Extract a shared module, as `sighting.rs` does for the sighting tools.
- `cas.rs` and `isin.rs`: the same "cached `page_html` per host, then fill placeholders" logic.
- `deep_insight.rs:152-170` and `deep_out_of_sight.rs:318-340`: near-identical `rss()` builders and diff formatting. Move them into `sighting`.
- `isbn2wiki.rs:226-290`: three citation builders that differ only in field names. Use a table per `Format`.
- Buggregator: the "upsert url_issue and user_issue with CREATOR precedence" block is copied 4 times (`update/mod.rs:190-210`, `wiki.rs:201-221`, `forge.rs:285-301`, `phabricator.rs:195-211`), and the copies have already drifted. The "maintainer had the last word" check appears in both `wiki.rs:253` and `tidy.rs:65`. `"Magnus Manske"` is hard-coded in `api.rs:19` and `toolinfo.rs:99` instead of using `MAINTAINER`.
- Small copies: `text_or` and `category_title` (`not_in_the_other_language` / `usualsuspects`); the sort "by count descending, then title" written 8 times; hand-rolled ucfirst (`oauth_uploader`, and `wiki2playlist::display_title`, which also shadows `replicas::display_title`); whitespace collapsing (`makeref`, `multidesc`, while `map2wp::collapse_whitespace` exists); query strings built by hand with `percent_encode` in `newpages`, `shortpages` and `no_information`.

### Types ("parse, don't validate")
- `config.rs:30`: `public_url: String` is concatenated into URLs, so a trailing slash or a typo only shows up at runtime. Deserialize it as `url::Url`, or check it at load time.
- `jobs/mod.rs:48, 90-93`: `IssueStatus { status: String }` is checked by hand. Use a `clap::ValueEnum`.
- `terminator/update.rs:41, 94-100`: `TYPES: &[&str]` duplicates the `SearchType` enum as strings, and an unknown string silently falls through to `sites`.
- `terminator/mod.rs:238-242, 581-587`: `LabelGroup.languages` is stored as a pre-joined string and split again for lookups. Keep a `Vec`.
- `terminator/mod.rs:107-139`: one `Request` struct with 17 mostly optional fields serves search, OAuth, edit and the API. Split it into `SearchRequest` and `EditRequest`.
- `wiki_todo.rs:207-325, 486-633`: `analyze` is about 120 lines, and the `check_*` functions take 7–12 parameters (`#[allow(clippy::too_many_arguments)]`). Bundle them into an `Article` struct.

### Minor
- `terminator/update.rs:268-274`: builds throwaway `Item`s with empty sets just to call `insert_batch`.
- `terminator/query.rs:295, 322`: clones the cached `Vec`s (about 500 language pairs) on every call. Return the `Arc`.
- `jobs/monitor.rs:55`: builds its own `reqwest::Client` instead of `state.http`.
- `multidesc.rs:22-24`: `LazyLock<Option<Regex>>` instead of the crate's `regex()` helper.
- `buggregator/dedupe.rs:221-263`: collapsing duplicates throws away the duplicate's manually set tool and priority. This is a one-off tool that has already been run, so it only matters if it is run again.
