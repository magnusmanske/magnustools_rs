//! Shared parts of the Erwin85 tools (`newpages`, `shortpages`): paging
//! parameters, namespace parsing and pager links.

pub const DEFAULT_LIMIT: u64 = 100;
pub const MAX_LIMIT: u64 = 500;
/// A larger offset would only scan the replica.
pub const MAX_OFFSET: u64 = 1_000_000;

pub fn limit(value: Option<&str>) -> u64 {
    value.and_then(|value| value.trim().parse().ok()).unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT)
}

pub fn offset(value: Option<&str>) -> u64 {
    value.and_then(|value| value.trim().parse().ok()).unwrap_or(0).min(MAX_OFFSET)
}

/// A namespace ID; empty means the main namespace, `-1` all of them.
pub fn namespace(value: &str) -> Result<i64, String> {
    match value.trim() {
        "" => Ok(0),
        value => value.parse().map_err(|_| format!("“{value}” is not a namespace ID.")),
    }
}

/// The SQL condition limiting `column` to a namespace; empty for all of them.
pub fn namespace_condition(column: &str, namespace: i64, invert: bool) -> String {
    match (namespace, invert) {
        (-1, _) => String::new(),
        (_, true) => format!("AND {column} != ?"),
        (_, false) => format!("AND {column} = ?"),
    }
}

/// A link to `path` with URL-encoded parameters.
pub fn url(path: &str, pairs: &[(&str, &str)]) -> String {
    format!("{path}?{}", crate::web::query_string(pairs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paging_parameters() {
        assert_eq!((limit(None), limit(Some("0")), limit(Some("900"))), (100, 1, 500));
        assert_eq!((offset(None), offset(Some("x")), offset(Some("9999999"))), (0, 0, MAX_OFFSET));
    }

    #[test]
    fn namespaces() {
        assert_eq!(namespace(""), Ok(0));
        assert_eq!(namespace(" 6 "), Ok(6));
        assert_eq!(namespace("-1"), Ok(-1));
        assert!(namespace("main").is_err());
        assert_eq!(namespace_condition("p.page_namespace", -1, false), "");
        assert_eq!(namespace_condition("p.page_namespace", 6, false), "AND p.page_namespace = ?");
        assert_eq!(namespace_condition("page_namespace", 6, true), "AND page_namespace != ?");
    }

    #[test]
    fn urls_are_encoded() {
        assert_eq!(
            url("/newpages/", &[("language", "de"), ("ns", "0"), ("x", "a b")]),
            "/newpages/?language=de&ns=0&x=a%20b"
        );
    }
}
