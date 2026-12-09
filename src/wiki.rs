//! Wikimedia wikis and page titles; see [`wikimisc::wiki`] and
//! [`wikimisc::title`].

pub use wikimisc::title::*;
pub use wikimisc::wiki::{UnknownWiki, Wiki, is_language_code};

/// The default language and project of the old tools' `language`/`project`
/// parameters.
pub const DEFAULT_LANGUAGE: &str = "en";
pub const DEFAULT_PROJECT: &str = "wikipedia";
/// The German Wikipedia, which some of the old tools started on.
pub const DEFAULT_LANGUAGE_DE: &str = "de";
/// The Commons tools' `language`/`project` pair; Commons forces the project.
pub const COMMONS_LANGUAGE: &str = "commons";
pub const COMMONS_PROJECT: &str = "wikimedia";
/// The old tools' `project` value for Wikipedia, which [`Wiki::from_params`]
/// resolves to `wikipedia`.
pub const WIKIPEDIA_PROJECT: &str = "wiki";

/// The defaults above, for `serde(default = …)` on request structs.
pub fn default_language() -> String {
    DEFAULT_LANGUAGE.to_string()
}

pub fn default_de() -> String {
    DEFAULT_LANGUAGE_DE.to_string()
}

pub fn default_project() -> String {
    DEFAULT_PROJECT.to_string()
}

pub fn default_commons_language() -> String {
    COMMONS_LANGUAGE.to_string()
}

pub fn default_commons_project() -> String {
    COMMONS_PROJECT.to_string()
}

pub fn default_wikipedia_project() -> String {
    WIKIPEDIA_PROJECT.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct Defaults {
        #[serde(default = "default_language")]
        language: String,
        #[serde(default = "default_project")]
        project: String,
    }

    #[test]
    fn request_defaults() {
        assert_eq!((default_language(), default_project()), ("en".into(), "wikipedia".into()));
        assert_eq!(default_de(), "de");
        assert_eq!((default_commons_language(), default_commons_project()), ("commons".into(), "wikimedia".into()));
        assert_eq!(default_wikipedia_project(), "wiki");
    }

    #[test]
    fn serde_uses_the_request_defaults() {
        let defaults: Defaults = serde_urlencoded::from_str("").unwrap();
        assert_eq!((defaults.language.as_str(), defaults.project.as_str()), (DEFAULT_LANGUAGE, DEFAULT_PROJECT));
    }

    #[test]
    fn params_use_the_commons_and_wikipedia_defaults() {
        let project =
            |language: &str, project: &str| Wiki::from_params(language, project).unwrap().project().to_string();
        assert_eq!(project(COMMONS_LANGUAGE, ""), COMMONS_PROJECT);
        assert_eq!(project("de", ""), DEFAULT_PROJECT);
        assert_eq!(project("de", WIKIPEDIA_PROJECT), DEFAULT_PROJECT);
        assert!(Wiki::from_params("xx", "evil").is_err());
    }
}
