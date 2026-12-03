-- Schema for the second source pass, 2026-12-03.
--
-- `wiki_page.mode` lets a page be scanned as a whole (Community Wishlist
-- proposals) or only for sections that name a tool (village pumps).
--
-- `PHABRICATOR` is the site of tasks imported from Magnus' public Phabricator
-- profile. Apply this before deploying the updater code that writes it; the
-- existing code ignores the new column and enum value.

ALTER TABLE `wiki_page`
  ADD COLUMN IF NOT EXISTS `mode` ENUM('SECTIONS','TOOL_SECTIONS','PAGE') NOT NULL DEFAULT 'SECTIONS' AFTER `tool_hint`;

ALTER TABLE `issue` MODIFY `site`
  ENUM('WIKI','GITHUB','BITBUCKET','TWITTER','WIKIDATA','GITLAB','CODEBERG','GITLAB_WMF','PHABRICATOR')
  NOT NULL DEFAULT 'WIKI';

ALTER TABLE `user` MODIFY `site`
  ENUM('WIKI','GITHUB','BITBUCKET','TWITTER','WIKIDATA','GITLAB','CODEBERG','GITLAB_WMF','PHABRICATOR')
  NOT NULL DEFAULT 'WIKI';
