-- `tool` and `git_repo` rows for the `gnd` Rust crate, 2026-12-20.
--
-- Read-only access to the Gemeinsame Normdatei (GND); published on crates.io.
-- Like the other code-only crates (`2026-11-25-tool-repos.sql`) it has no
-- webservice of its own (`has_webservice=0`), so the URL is informational.
-- The older `gnd` row (subdomain `wikidata-todo`) is the wikidata-todo GND
-- import page; this row is the library, hence an empty subdomain.

START TRANSACTION;

INSERT INTO tool (name, subdomain, description, webserver_type, own_oauth, using_logging, note, url, toolhub, has_webservice, is_active)
SELECT 'gnd', '', 'Read-only access to the Gemeinsame Normdatei (GND/DNB/lobid-gnd)', '', 'N/A', 'N/A', 'code only', 'https://crates.io/crates/gnd', '', 0, 1
 WHERE NOT EXISTS (SELECT 1 FROM tool WHERE name='gnd' AND subdomain='' AND note='code only');
SET @gnd = (SELECT id FROM tool WHERE name='gnd' AND subdomain='' AND note='code only' ORDER BY id LIMIT 1);

INSERT INTO git_repo (html_url, repo_type, tool_id)
SELECT 'https://github.com/magnusmanske/gnd', 'GITHUB', @gnd
 WHERE NOT EXISTS (SELECT 1 FROM git_repo WHERE html_url='https://github.com/magnusmanske/gnd' AND repo_type='GITHUB' AND tool_id=@gnd);

COMMIT;
