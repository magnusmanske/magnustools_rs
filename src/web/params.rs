//! Request parameters the way the old PHP tools read them (`$_REQUEST`):
//! from the query string and, for form posts, the body. Forms keep working
//! whether they use GET or POST, and links to results keep working too.

use super::AppError;
use axum::body::Bytes;
use axum::extract::{FromRequest, Request};
use axum::http::header;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};

/// Deserializes `T` from query and form parameters; on a repeated name the
/// last value wins, so the body beats the query string, as in PHP.
#[derive(Debug, Clone)]
pub struct Params<T>(pub T);

impl<S: Send + Sync, T: DeserializeOwned> FromRequest<S> for Params<T> {
    type Rejection = AppError;

    async fn from_request(request: Request, state: &S) -> Result<Self, AppError> {
        let query = request.uri().query().unwrap_or_default().to_string();
        let is_form = request
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("application/x-www-form-urlencoded"));
        let body = match is_form {
            true => Bytes::from_request(request, state).await.map_err(|e| AppError::BadRequest(e.body_text()))?,
            false => Bytes::new(),
        };
        merge(&query, &body).map(Params)
    }
}

fn merge<T: DeserializeOwned>(query: &str, body: &[u8]) -> Result<T, AppError> {
    wikimisc::web::params::merge(query, body).map_err(|e| AppError::BadRequest(e.to_string()))
}

/// A PHP checkbox value: any value but the empty string or `"0"` is on, and
/// an absent parameter is off.
pub fn php_bool_str(value: Option<&str>) -> bool {
    value.is_some_and(|value| !value.is_empty() && value != "0")
}

/// Deserializes a PHP checkbox into a `bool`. Use with
/// `#[serde(default, deserialize_with = "php_bool")]`.
pub fn php_bool<'de, D: Deserializer<'de>>(deserializer: D) -> Result<bool, D::Error> {
    Ok(php_bool_str(Option::<String>::deserialize(deserializer)?.as_deref()))
}

/// `key=value&…`, URL-encoded for a query string.
pub fn query_string(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(key, value)| format!("{key}={}", crate::wiki::percent_encode(value)))
        .collect::<Vec<_>>()
        .join("&")
}

/// A numeric request parameter: `value` parsed, clamped to `min..=max`, or
/// `default` when it is absent or not a number.
pub fn bounded<T>(value: Option<&str>, default: T, min: T, max: T) -> T
where
    T: std::str::FromStr + Ord + Copy,
{
    value.and_then(|value| value.trim().parse().ok()).unwrap_or(default).clamp(min, max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Deserialize, PartialEq)]
    struct P {
        #[serde(default)]
        text: String,
        depth: Option<u32>,
        doit: Option<String>,
    }

    #[test]
    fn query_and_body_merge_with_the_body_winning() {
        let p: P = merge("text=from+query&depth=3", b"text=from%20body&doit=1").unwrap();
        assert_eq!(p, P { text: "from body".into(), depth: Some(3), doit: Some("1".into()) });
    }

    #[test]
    fn missing_and_invalid() {
        let p: P = merge("", b"").unwrap();
        assert_eq!(p, P { text: String::new(), depth: None, doit: None });
        assert!(merge::<P>("depth=deep", b"").is_err());
    }

    #[test]
    fn numeric_parameters_are_bounded() {
        assert_eq!(bounded::<u32>(None, 5, 1, 10), 5);
        assert_eq!(bounded(Some(" 7 "), 5, 1, 10), 7);
        assert_eq!(bounded(Some("0"), 5u32, 1, 10), 1);
        assert_eq!(bounded(Some("99"), 5u32, 1, 10), 10);
        assert_eq!(bounded(Some("deep"), 5u32, 1, 10), 5);
    }

    #[derive(Debug, Deserialize, PartialEq)]
    struct Flags {
        #[serde(default, deserialize_with = "php_bool")]
        on: bool,
    }

    #[test]
    fn php_checkboxes_are_booleans() {
        for (query, expected) in [("", false), ("on=", false), ("on=0", false), ("on=1", true), ("on=yes", true)] {
            assert_eq!(merge::<Flags>(query, b"").unwrap(), Flags { on: expected }, "{query}");
        }
    }
}
