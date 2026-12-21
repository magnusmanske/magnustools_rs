# magnustools_rs

The web service and background jobs of [magnustools](https://magnustools.toolforge.org/),
a [Toolforge](https://toolforge.org/) tool by Magnus Manske: small tools for
Wikimedia projects, the tool list, a usage logger, an OAuth uploader, and the
[Buggregator](https://magnustools.toolforge.org/buggregator/) issue tracker
and service dashboard.

It also hosts what is left of [magnus-toolserver](https://codeberg.org/magnusmanske/magnus-toolserver),
whose addresses all redirect to the same path here.

This replaces the PHP version, [magnustools on Codeberg](https://codeberg.org/magnusmanske/magnustools/).
That repository stays in use for what is not a web service: the PHP library
other tools include, and the shared static files (`public_html/resources/`),
which this service serves from its checkout.

## Tools

Each tool lives at `/<name>/`; its old address, `/<name>.php`, redirects there
(permanently, keeping the query string and, for POST, the body). To retire an
old tool's subdomain, use Toolforge's redirect container; see `PHP2RUST.md`.

| Path | What it does |
|---|---|
| `/` | The list of all tools |
| `/add_information/` | Rewrites a file description into an `{{Information}}` template, for the user to save (formerly add-information.toolforge.org) |
| `/artniw/` | Pages without interwiki links, optionally inside a category tree and among pages using a template (formerly joanjoc.toolforge.org) |
| `/authority_control/` | VIAF lookup (JSON/JSONP) |
| `/blockfinder/` | The global and local blocks that apply to an IP address (formerly erwin85.toolforge.org) |
| `/bong/` | One search box over Wikipedia, Commons, Wikinews, Wiktionary, places |
| `/can_i_haz_files/` | A shell script to download all files in a Commons category tree (formerly magnustools.toolforge.org) |
| `/cas/` | Links for a CAS registry number |
| `/catnap/` | Articles in a category, grouped by their other categories (formerly catnap.toolforge.org) |
| `/commonsapi/` | XML (or JSON) summary of Commons files |
| `/contribs/` | The contributions of several users, interleaved by time (formerly erwin85.toolforge.org) |
| `/coord_gen/` | German Wikipedia's `{{Coordinate}}` from degrees |
| `/deep_insight/` | Pages in a category tree that have never been sighted (formerly sighting.toolforge.org) |
| `/deep_out_of_sight/` | Pages in a category tree whose latest revision has not been sighted, optionally with the changes since then (formerly sighting.toolforge.org) |
| `/dnb_link_finder/` | Wikipedia pages linking to Google Books copies of DNB volumes (formerly dnbtools.toolforge.org) |
| `/dnb_ratios/` | Wikisource DNB word counts against English Wikipedia article lengths (formerly dnbtools.toolforge.org) |
| `/dnb_wikisource/` | Broken author, biography and transclusion links in the Wikisource DNB (formerly dnbtools.toolforge.org) |
| `/filterdone/` | Removes list entries from a wiki page whose linked page already exists (formerly magnus-toolserver.toolforge.org) |
| `/file-siblings/` | A file's neighbours in its categories and in the articles that use it (formerly file-siblings.toolforge.org) |
| `/filedupes/` | Files marked as duplicates, by uploader or by category (formerly filedupes.toolforge.org) |
| `/flickrfree/` | Latest freely licensed Flickr photos |
| `/forest4trees/` | Articles that may be missing from a category tree |
| `/get_article_intro/` | An article's first paragraph (JSON/JSONP) |
| `/get_distinct_authors/` | Who edited a set of articles |
| `/herding_sheep/` | Recent edits by a group of users |
| `/html2wiki/`, `/tab2wiki/` | HTML or spreadsheet tables to wiki markup |
| `/icommons/` | Commons for small screens: picture of the day, search, files, categories (formerly icommons.toolforge.org) |
| `/isbn2wiki/` | Book metadata by ISBN from several catalogues, as wiki-markup references (formerly isbn2wiki.toolforge.org) |
| `/isin/` | Links to financial databases for an ISIN (formerly isin.toolforge.org) |
| `/logger/` | Counts tool uses (JSON/JSONP) |
| `/makeref/` | A citation template filled in from a form; types and fields from `MakeRef/<Language>` on Meta (formerly makeref.toolforge.org) |
| `/map2wp/` | Candidate English Wikipedia articles for Wikisource DNB biographies without a Wikipedia link (formerly dnbtools.toolforge.org) |
| `/metronom/` | Page views of the articles a user started |
| `/missingtopics/` | Red links of an article or category tree, ranked by demand (formerly missingtopics.toolforge.org) |
| `/misstake/` | Red links on some pages, ranked by how wanted they are |
| `/multidesc/` | Multi-language descriptions for a Commons file or article (formerly multidesc.toolforge.org) |
| `/new-page-linker/` | New articles, their backlinks and possible missing links (formerly new-page-linker.toolforge.org) |
| `/newpages/` | Pages created within a time range (formerly erwin85.toolforge.org) |
| `/no_information/` | Files without an `{{Information}}` or similar template (formerly add-information.toolforge.org) |
| `/not-in-the-other-language/` | Wikidata items with a page in one wiki but not another, optionally limited by a category tree or PagePile (formerly not-in-the-other-language.toolforge.org) |
| `/oauth_uploader/` | Uploads to Commons under the user's account |
| `/prepbio/` | Wikitext for a new biography |
| `/quick_counter/` | A user's edits per namespace |
| `/randomarticle/`, `/random_image_commons_subcat/` | A random page from a category tree |
| `/random_out_of_sight/` | A random selection of small unsighted changes (formerly sighting.toolforge.org) |
| `/redirector/` | Redirects a Wikipedia may want, from other languages' titles |
| `/related_places/` | The places a page links to, on a map, as KML or GeoJSON |
| `/shortpages/` | Pages shorter than 50 bytes, optionally without templates or with a single author (formerly erwin85.toolforge.org) |
| `/spacer/` | Links for a spacecraft designator |
| `/subpages/` | The subpages of a page, one title per line (formerly erwin85.toolforge.org) |
| `/sugart/` | Articles with many interwikis that are missing a link to one language (formerly joanjoc.toolforge.org) |
| `/talkcatintersect/` | Articles in one category tree whose talk pages are in another category (formerly erwin85.toolforge.org) |
| `/templator/` | A template, such as an infobox, filled in from a form; templates from `Templator/<Language>` on Meta (formerly templator.toolforge.org) |
| `/transparent/` | Find a translator |
| `/unused_files/` | Commons files not used in articles |
| `/uploader_distribution/` | Uploaders of a category tree |
| `/usualsuspects/` | The uploaders of the files in a category (Bad Boys), and files whose description pages have been left alone (Bad Old Ones) (formerly usualsuspects.toolforge.org) |
| `/wiki2playlist/` | M3U playlist from a wiki page or category |
| `/wiki_todo/` | Things to do in a random article, from `Wiki-ToDo/<Language>` on Meta (also at wiki-todo.toolforge.org) |
| `/wikidata-terminator/` | Wikidata items missing a label, description or sitelink (formerly wikidata-terminator.toolforge.org; `/api.php` kept) |
| `/wp_data_url/` | An article with its images inlined |
| `/xcontribs/` | How a user's edits are spread over the Wikimedia projects (formerly erwin85.toolforge.org) |
| `/buggregator/api/` | Buggregator API; the front-end (`public/buggregator/`) has the issue list with per-issue pages, the service dashboard, and the usage dashboard (what the logger counted) |
| `/buggregator/ingest.php` | Service dashboard pushes from `wikimisc` telemetry (also `/buggregator/ingest/`; not a redirect, as the client does not follow those) |
| `/toolinfo_buggregator.json` | Toolinfo for tools not on Toolhub yet |

Uses of the tools are counted in the telemetry (`tool_uses_total`, with
`tool_requests_total` for all requests, in `src/tools/mod.rs`): a request
counts if it brings parameters and does not fail, so opening an empty form
does not. Telemetry pushes (`/buggregator/ingest*`) and logger calls
(`/logger*`) are ecosystem-internal, not user traffic: they are excluded from
the request metrics (`UNCOUNTED_PATHS` in `src/web/mod.rs`), and the logger is
also excluded from `tool_requests_total`/`tool_uses_total`. The service
dashboard's hourly maintenance copies the uses of the
last complete days into the tool database's usage log, as tool `magnustools`
with the tool's name as method (`src/buggregator/dashboard/daily_uses.rs`);
it does the same for wikidata-todo, and for any service that reports
`tool_uses_total`). The logger itself (`/logger/`) is for the other tools; it
only increments tool/method pairs already in `logging_tools`, so it cannot be
used to grow that table. New rows are added by the telemetry copy above or by
hand.

The tools with their own interface keep their files in `public/`, built into
the binary (`src/web/apps.rs`): the Buggregator front-end, and from
magnus-toolserver `thetalkpage/` and `ts2/geneawiki/`, `ts2/geneawiki2/`
(family trees from Wikidata); also the `commcomm/` files that Commons'
`MediaWiki:Commander.js` loads. Changes to them belong here, not in the PHP
checkout, whose copies are no longer served.

So all tools work without the PHP checkout. If `public_html` is configured,
anything else comes from there: the libraries other tools load
(`resources/`), and pages of retired tools, if their type is on an allowlist
(`src/web/static_files.rs`). Retired addresses redirect or answer 410
(`src/web/legacy.rs`).

## Code

- `src/tools/`: one module per tool; `templates/tools/` their pages.
- `public/`: the HTML, JavaScript and CSS of the tools with their own interface.
- `src/buggregator/`: API, ingest, dashboard, and the update job.
- `src/jobs/`: background jobs and admin commands.
- `src/web/`: routing, errors, parameters, static files. `templates/base.html`
  and `assets/style.css` give all pages one look.
- `src/wiki.rs`, `src/mediawiki.rs`, `src/replicas.rs`, `src/tool_db.rs`,
  `src/oauth.rs`: wikis, their API and databases, the tool database, OAuth.
- `src/secrets.rs`: database credentials, OAuth consumers and the Flickr key,
  read once at start-up before the sandbox is applied.
- `src/sandbox.rs`: the Landlock policy for the web service and each job
  command (see Sandbox below).
- `bookmeta` (the [crate](https://crates.io/crates/bookmeta), repository
  `https://github.com/magnusmanske/bookmeta`): ISBN validation and catalogue
  lookups, shared with other tools. Set `google_books_api_key` in
  `config.json` to use the quota-based Google Books API instead of its legacy
  feed.

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

## Run locally

```bash
cp config.json.template config.json   # public_html (a magnustools checkout) is optional
cargo run -- --port 8000
```

Database tools need the tool's `replica.my.cnf` next to `config.json` (or
wherever `replica_credentials` points), with `local='true'` and a `[tunnels]`
section giving each tunnel a local port (see the `toolforge` crate). Open the
tunnels with:

```bash
TOOL_DATA_DIR=$PWD toolforge-tunnel
```

For anything that writes to the tool database, point `tool_db.url` at a local
copy (`mysql://user@localhost/db?socket=…`); `sql/buggregator.sql` has the schema.

### Database migrations

`sql/` holds the reference schema and the one-off migrations. Back up the tool
database and stop the web service and jobs, then run them in order:

1. `2026-11-09-git-issue-site.sql`, `2026-11-09-wiki-duplicates.sql`
2. `2026-11-10-dedupe-prep.sql`, then `2026-11-10-unique-keys.sql`
3. `2026-11-10-utf8mb4.sql`, `2026-11-10-null-dates-tools.sql`,
   `2026-11-10-drop-legacy-views.sql`, `2026-11-10-token-hash-ascii.sql`
4. `2026-11-22-drop-api-issues-url.sql` — only after deploying the code that
   no longer reads the column
5. `2026-11-23-tool-php-versions.sql` — active PHP rows to `php8.4`
   (applied on the live tool database on 2026-11-23)
6. `2026-11-25-git-repos.sql` — moved and missing `git_repo` rows
   (applied on the live tool database on 2026-11-25)
7. `2026-11-25-tool-repos.sql` — `tool` rows for code-only projects and
   their `git_repo` rows (applied on the live tool database on 2026-11-25)
8. `2026-11-25-dead-repos.sql` — removes gone/archived `git_repo` rows
   (applied on the live tool database on 2026-11-25)
9. `2026-12-20-gnd-tool.sql` — `tool` and `git_repo` rows for the `gnd` crate
   (applied on the live tool database on 2026-12-20)

A database from before the 2026-11-10 cleanup has to lose its duplicate issues,
users, texts and links before `2026-11-10-unique-keys.sql` can add the natural
keys. That cleanup was a one-off `buggregator-dedupe` command and is no longer
part of the binary; use it from git history, with the web service and jobs
stopped, if you still need it.

## Jobs

The same binary runs the background jobs: `magnustools_rs --help` lists them,
and `jobs.yaml` schedules them on Toolforge. Service dashboard administration
is `magnustools_rs dashboard add|rotate|enable|disable|list|reinfer`. The daily
`terminator-refresh` job rebuilds the Wikidata Terminator's candidate index.
The Buggregator update runs hourly. Wiki talk pages are checked every run;
GitHub is checked every hour when `github_token` (or `$GITHUB_TOKEN`) is set,
otherwise with the other rate-limited sources (Codeberg, Toolhub, Wikidata and
the Community Wishlist) at 03:37. A token raises GitHub's anonymous 60
requests/hour limit to 5,000. To run every source now, use
`./buggregator_update.sh`.

Alerts go to `monitor.mail_to`. The `monitor` job covers tools without a
dashboard service (a blocked bot, a web address that does not answer with
200); `dashboard-alerts` covers the services on the dashboard (no report for
ten minutes, no working web address, crash loops, memory). Each problem is
mailed once, and again each day while it lasts; the dashboard and usage pages
show the failing web addresses as well.

## Sandbox

After start-up the process restricts itself with
[Landlock](https://docs.kernel.org/userspace-api/landlock.html): only the
paths and TCP ports each command needs remain accessible. The config key
`sandbox` is `off`, `best-effort` (default) or `require`; `$MAGNUSTOOLS_SANDBOX`
overrides it (`MAGNUSTOOLS_SANDBOX=off` rolls back without a config change).
On macOS Landlock does not exist, so the sandbox is a no-op there.

The policy is in `src/sandbox.rs` (unit-tested per command), applied in
`main()` **before** the Tokio runtime is built, because Landlock only covers
the calling thread and threads created afterwards. Credentials, OAuth files,
the config file and the Flickr key are read into `Secrets` first and are never
granted. After start-up:

| Command | Read-only | Read-write | Connect | Bind |
|---|---|---|---|---|
| web service | system paths, `public_html`, `dnb_wordcount_file`, `most_wanted_dir`, `monitor.status_page` | temp dir (OAuth uploader downloads) | 53, 80, 443, 3306 | `$PORT` |
| `monitor` | system paths | `monitor.status_page`, `monitor.state_file` | 25, 53, 80, 443, 3306 | none |
| `dashboard-alerts` | system paths | `monitor.dashboard_state_file` | 25, 53, 3306 | none |
| `most-wanted` | system paths | `most_wanted_dir` | 53, 3306 | none |
| other jobs and admin commands | system paths | none | 53, 80, 443, 3306 | none |

System paths are narrowly the shared libraries, CA bundle, DNS/NSS
configuration, `/dev/null`, `/dev/urandom`, the cgroup and the individual
`/proc/self/*` files process statistics and telemetry read; `/proc/self/environ`
is not granted. Nothing is executable. The monitor's single-file state files
are created empty before the restriction if missing, because Landlock file
rules bind to the inode; they are rewritten in place.

Each command logs one line at start-up, for example:

```text
Sandbox (best-effort): fully enforced (Landlock: ABI 4)
```

Grep for `Sandbox`. `Landlock: ABI 4` or higher means TCP ports are enforced
too; `ABI 1`–`3` means filesystem rules only. `not available` means the kernel
lacks `CONFIG_LSM=landlock` or the container's seccomp profile blocks the
`landlock_*` syscalls. `best-effort` logs and continues; `require` refuses to
start unless the sandbox is fully enforced. The status is also pushed to the
service dashboard as `magnustools_sandbox_enforced` (0 not enforced, 1 partial,
2 fully) and `magnustools_sandbox_abi`.

This is containment for a file-read or code-execution bug, not protection
against SQL injection, XSS, CSRF or SSRF by host name, and not for secrets
already in memory. Any new file, directory, executable or port a command opens
after start-up must be added to `src/sandbox.rs`; the Linux integration test is
`tests/sandbox.rs`.

## Deploy

On Toolforge, as the `magnustools` tool:

```bash
./build.sh                                              # build the image from GitHub
toolforge webservice buildservice restart --mount=all   # or start, the first time
toolforge jobs load jobs.yaml
```

The service reads `$TOOL_DATA_DIR/magnustools_rs.json` (see
`config.json.template` and the `Procfile`).

The tools' old subdomains redirect here with Toolforge's
[`redirect` container](https://wikitech.wikimedia.org/wiki/Tool:Containers):
`REDIRECT_HOST=magnustools.toolforge.org`, and `REDIRECT_PATH=/<tool>/` where the
old site was a single page. It keeps the query string, and its 308 keeps a POST
body. `erwin85` still serves PHP pages that were not ported, so its lighttpd
redirects only cover the ported paths.

## License

GPL-2.0-or-later
