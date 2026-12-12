//! Plain HTTP GET with friendly errors.

use std::time::Duration;
use ureq::ResponseExt;

pub const UA: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:128.0) Gecko/20100101 Firefox/128.0 MeTube/2";
const MAX_BYTES: u64 = 8_000_000;

#[derive(Debug, Clone)]
pub struct FetchError {
    pub title: String,
    pub hint: String,
}

impl FetchError {
    pub fn new(title: impl Into<String>, hint: impl Into<String>) -> Self {
        FetchError { title: title.into(), hint: hint.into() }
    }
}

pub struct Fetched {
    pub body: Vec<u8>,
    pub content_type: String,
    pub final_url: String,
}

pub fn get(url: &str, timeout_secs: u64) -> Result<Fetched, FetchError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .build()
        .into();
    let resp = agent
        .get(url)
        .header("User-Agent", UA)
        .header("Accept", "application/atom+xml, application/rss+xml, application/xml;q=0.9, text/html;q=0.5, */*;q=0.1")
        .call();
    match resp {
        Ok(mut r) => {
            let content_type = r.headers().get("content-type").and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
            let final_url = r.get_uri().to_string();
            let body = r
                .body_mut()
                .with_config()
                .limit(MAX_BYTES)
                .read_to_vec()
                .map_err(|e| FetchError::new("Couldn't read the response", e.to_string()))?;
            Ok(Fetched { body, content_type, final_url })
        }
        Err(ureq::Error::StatusCode(code)) => Err(match code {
            401 | 403 => FetchError::new(
                format!("Access denied (HTTP {code})"),
                "For a private Invidious feed, check the token in the link is still valid (Invidious → Preferences → “Subscriptions RSS”). Some instances also block automated requests.",
            ),
            404 => FetchError::new("Not found (HTTP 404)", "The link may be wrong, or the channel/playlist was deleted."),
            429 => FetchError::new("Rate-limited (HTTP 429)", "The site is getting too many requests. MeTube will try again later."),
            c if c >= 500 => FetchError::new(
                format!("The site is having problems (HTTP {c})"),
                "Invidious instances go down often — try again later or use another instance.",
            ),
            c => FetchError::new(format!("HTTP error {c}"), ""),
        }),
        Err(e) => Err(FetchError::new("Couldn't reach the site", format!("Check your internet connection. ({e})"))),
    }
}
