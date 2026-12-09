-- One-off preparation for the 2026-11-10 issue/user/text dedupe.
--
-- These columns and indexes are in `buggregator.sql`; this file is for
-- databases created before then. Nothing here is destructive.
--
-- A database that still holds duplicate rows has to lose them before
-- `2026-11-10-unique-keys.sql` can be applied; that was the old one-off
-- `buggregator-dedupe` command, available from git history.

-- Text is deduplicated by SHA-256 from now on. Existing rows get their hash
-- filled in; `text` is mediumtext, so this is the only practical index.
ALTER TABLE `text`
  ADD COLUMN `hash` char(64) NOT NULL DEFAULT '' COMMENT 'SHA-256 of text, so equal texts are stored once';
UPDATE `text` SET `hash`=LOWER(SHA2(`text`,256)) WHERE `hash`='';
ALTER TABLE `text` MODIFY `hash` char(64) NOT NULL;

-- The issue list filters and default sort; `text_id` no longer scans `text`.
ALTER TABLE `issue`
  ADD KEY `tool_status` (`tool`,`status`),
  ADD KEY `date_last` (`date_last`);

-- The usage dashboard asks for each tool's last used day.
ALTER TABLE `logging_uses`
  ADD KEY `date` (`date`);

-- The hourly maintenance looks for stale, not-yet-ended instances.
ALTER TABLE `dash_instance`
  ADD KEY `ended_seen` (`ended_at`,`last_seen`);

-- Forge users are attributed from now on, so the enum must know their sites.
-- `issue.site` also needs GITLAB_WMF to match `git_issue.site`/`git_repo.repo_type`.
ALTER TABLE `issue`
  MODIFY `site` enum('WIKI','GITHUB','BITBUCKET','TWITTER','WIKIDATA','GITLAB','CODEBERG','GITLAB_WMF')
    NOT NULL DEFAULT 'WIKI';

ALTER TABLE `user`
  MODIFY `site` enum('WIKI','GITHUB','BITBUCKET','TWITTER','WIKIDATA','GITLAB','CODEBERG','GITLAB_WMF')
    NOT NULL DEFAULT 'WIKI';
