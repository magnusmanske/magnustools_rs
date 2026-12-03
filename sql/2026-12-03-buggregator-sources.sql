-- One-off source audit, 2026-12-03.
--
-- Adds repositories that the daily updater did not know about, and talk pages
-- that carry tool reports but were not in `wiki_page`. Pages are only added if
-- they exist, are not redirects, and discuss the tool (not a generic term).
--
-- Deliberately not added:
-- - `labswiki` (Wikitech): `Wiki::from_dbname` has no Wikitech entry, so the
--   updater cannot fetch it yet.
-- - archived or superseded repositories (`mixnmatch_rs`, `url2commons`,
--   `commonshelper`, `listeria`, `wikidata-todo`, ...).
-- - `Commons talk:Commons API` and `Wikidata talk:Authority control`: about the
--   general API/project, not Magnus' tools.
-- - `Talk:Bong`, `Diskussion:Gender`, `Diskussion:Metronom`, ...: generic terms,
--   not the tools of the same name.

START TRANSACTION;

-- catnap moved to magnustools but keeps its own source repository.
INSERT INTO git_repo (html_url, repo_type, tool_id)
SELECT 'https://github.com/magnusmanske/catnap', 'GITHUB', 6
 WHERE NOT EXISTS (SELECT 1 FROM git_repo
                   WHERE html_url='https://github.com/magnusmanske/catnap' AND repo_type='GITHUB' AND tool_id=6);

INSERT INTO git_repo (html_url, repo_type, tool_id)
SELECT 'https://codeberg.org/magnusmanske/filedupes', 'CODEBERG', 21
 WHERE NOT EXISTS (SELECT 1 FROM git_repo
                   WHERE html_url='https://codeberg.org/magnusmanske/filedupes' AND repo_type='CODEBERG' AND tool_id=21);

-- ToolFlow: UI and background service are separate repositories, both linked
-- from the live site.
INSERT INTO git_repo (html_url, repo_type, tool_id)
SELECT 'https://github.com/magnusmanske/toolflow', 'GITHUB', 224
 WHERE NOT EXISTS (SELECT 1 FROM git_repo
                   WHERE html_url='https://github.com/magnusmanske/toolflow' AND repo_type='GITHUB' AND tool_id=224);

INSERT INTO git_repo (html_url, repo_type, tool_id)
SELECT 'https://github.com/magnusmanske/toolflow_rs', 'GITHUB', 224
 WHERE NOT EXISTS (SELECT 1 FROM git_repo
                   WHERE html_url='https://github.com/magnusmanske/toolflow_rs' AND repo_type='GITHUB' AND tool_id=224);

INSERT INTO git_repo (html_url, repo_type, tool_id)
SELECT 'https://github.com/magnusmanske/drawshield', 'GITHUB', 350
 WHERE NOT EXISTS (SELECT 1 FROM git_repo
                   WHERE html_url='https://github.com/magnusmanske/drawshield' AND repo_type='GITHUB' AND tool_id=350);

INSERT INTO git_repo (html_url, repo_type, tool_id)
SELECT 'https://github.com/magnusmanske/quest', 'GITHUB', 391
 WHERE NOT EXISTS (SELECT 1 FROM git_repo
                   WHERE html_url='https://github.com/magnusmanske/quest' AND repo_type='GITHUB' AND tool_id=391);

INSERT INTO git_repo (html_url, repo_type, tool_id)
SELECT 'https://github.com/magnusmanske/pauken', 'GITHUB', 397
 WHERE NOT EXISTS (SELECT 1 FROM git_repo
                   WHERE html_url='https://github.com/magnusmanske/pauken' AND repo_type='GITHUB' AND tool_id=397);

-- Talk pages. The unique key `(wiki, page)` makes this idempotent. A
-- `tool_hint` is set only where the page clearly belongs to one tool;
-- `User talk:Magnus Manske` pages are matched per section instead.
INSERT IGNORE INTO wiki_page (wiki, page, tool_hint) VALUES
  ('wikidatawiki', 'User talk:Magnus Manske', NULL),
  ('enwikisource', 'User talk:Magnus Manske', NULL),

  ('metawiki', 'Talk:FIST', 22),
  ('metawiki', 'Talk:Flickr2Commons', 26),
  ('metawiki', 'Talk:Gulp', 38),
  ('metawiki', 'Talk:MakeRef', 192),
  ('metawiki', 'Talk:Templator', 223),
  ('metawiki', 'Talk:ToolTranslate', 226),
  ('metawiki', 'Talk:URL2Commons', 230),
  ('metawiki', 'Talk:WD4WP', 25),
  ('metawiki', 'Talk:WikiFlix', 402),

  ('commonswiki', 'Commons talk:Flickr2Commons', 26),

  ('wikidatawiki', 'Wikidata talk:Cradle', 13),
  ('wikidatawiki', 'Wikidata talk:Duplicity', 262),
  ('wikidatawiki', 'Wikidata talk:Mix''n''match', 195),
  ('wikidatawiki', 'Wikidata talk:Quest', 391),
  ('wikidatawiki', 'Wikidata talk:SourceMD', 220),
  ('wikidatawiki', 'Wikidata talk:TABernacle', 221),

  ('enwiki', 'Wikipedia talk:PetScan', 204),
  ('enwiki', 'Wikipedia talk:Wiki Shoot Me', 335),
  ('enwiki', 'User talk:Magnus Manske/ISIN', 43),

  ('dewiki', 'Benutzer Diskussion:Magnus Manske/Spacer', 179),
  ('dewiki', 'Benutzer Diskussion:Magnus Manske/ISIN', 43);

COMMIT;
