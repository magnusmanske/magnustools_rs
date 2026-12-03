-- Filtered discussion pages, 2026-12-03.
--
-- These high-traffic venues carry tool reports, but most sections are about
-- other things. They are imported with `mode='TOOL_SECTIONS'`, so the updater
-- only takes sections that name one of the tools.
--
-- **Apply after deploying the updater code that reads `wiki_page.mode`.**
-- The previous code ignores the column and would import every section.

INSERT IGNORE INTO `wiki_page` (`wiki`, `page`, `tool_hint`, `mode`) VALUES
  ('commonswiki', 'Commons:Village pump', NULL, 'TOOL_SECTIONS'),
  ('commonswiki', 'Commons:Village pump/Technical', NULL, 'TOOL_SECTIONS'),
  ('commonswiki', 'Commons:Village pump/Proposals', NULL, 'TOOL_SECTIONS'),
  ('commonswiki', 'Commons:Help desk', NULL, 'TOOL_SECTIONS'),

  ('wikidatawiki', 'Wikidata:Project chat', NULL, 'TOOL_SECTIONS'),
  ('wikidatawiki', 'Wikidata:Bot requests', NULL, 'TOOL_SECTIONS'),

  ('enwiki', 'Wikipedia:Village pump (technical)', NULL, 'TOOL_SECTIONS'),
  ('enwiki', 'Wikipedia:Village pump (proposals)', NULL, 'TOOL_SECTIONS'),
  ('enwiki', 'Wikipedia:Help desk', NULL, 'TOOL_SECTIONS'),
  ('enwiki', 'Wikipedia:Teahouse', NULL, 'TOOL_SECTIONS'),
  ('enwiki', 'Wikipedia:Bot requests', NULL, 'TOOL_SECTIONS'),

  ('dewiki', 'Wikipedia:Fragen zur Wikipedia', NULL, 'TOOL_SECTIONS'),
  ('dewiki', 'Wikipedia:Auskunft', NULL, 'TOOL_SECTIONS'),
  ('dewiki', 'Wikipedia:Verbesserungsvorschläge', NULL, 'TOOL_SECTIONS'),
  ('dewiki', 'Wikipedia:Bots/Anfragen', NULL, 'TOOL_SECTIONS'),

  ('enwikisource', 'Wikisource:Scriptorium', NULL, 'TOOL_SECTIONS'),
  ('specieswiki', 'Wikispecies:Village Pump', NULL, 'TOOL_SECTIONS');
