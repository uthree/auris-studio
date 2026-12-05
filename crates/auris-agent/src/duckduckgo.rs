//! Optional-key web discovery through DuckDuckGo's non-JavaScript results page.

use crate::SearchResult;
use html5ever::{
    tendril::StrTendril,
    tokenizer::{
        BufferQueue, EndTag, StartTag, Token, TokenSink, TokenSinkResult, Tokenizer,
        states::RawKind,
    },
};
use reqwest::{Client, StatusCode, Url};

const SEARCH: &str = "https://html.duckduckgo.com/html/";
const MAX_BYTES: usize = 1024 * 1024;

pub(crate) async fn search(
    client: &Client,
    query: &str,
    limit: usize,
) -> Result<Vec<SearchResult>, String> {
    let mut response = client
        .get(SEARCH)
        .header("Accept", "text/html")
        .query(&[("q", query)])
        .send()
        .await
        .map_err(|error| format!("Could not reach DuckDuckGo: {}", error.without_url()))?;
    if response.status() == StatusCode::ACCEPTED
        || response.status() == StatusCode::TOO_MANY_REQUESTS
    {
        return Err("DuckDuckGo did not serve results for this request. You can retry later or supply a source URL.".into());
    }
    if !response.status().is_success() {
        return Err(format!(
            "DuckDuckGo search returned HTTP {}",
            response.status()
        ));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("Could not read DuckDuckGo results: {}", error.without_url()))?
    {
        if body.len() + chunk.len() > MAX_BYTES {
            return Err("DuckDuckGo results page exceeds 1 MiB".into());
        }
        body.extend_from_slice(&chunk);
    }
    parse(&String::from_utf8_lossy(&body), limit)
}

fn parse(html: &str, limit: usize) -> Result<Vec<SearchResult>, String> {
    let mut input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(html));
    let mut tokenizer = Tokenizer::new(Results::default(), Default::default());
    let _ = tokenizer.feed(&mut input);
    tokenizer.end();
    let Results {
        mut links,
        no_results,
        challenge,
        ..
    } = tokenizer.sink;
    if challenge || (links.is_empty() && !no_results) {
        return Err("DuckDuckGo did not return a readable results page. Try again later or supply a source URL.".into());
    }
    links.truncate(limit);
    Ok(links)
}

#[derive(Default)]
struct Results {
    links: Vec<SearchResult>,
    capture: Option<Capture>,
    snippet_for: Option<usize>,
    no_results: bool,
    challenge: bool,
}

struct Capture {
    element: String,
    nesting: usize,
    text: String,
    url: Option<String>,
}

impl TokenSink for Results {
    type Handle = ();

    fn process_token(&mut self, token: Token, _: u64) -> TokenSinkResult<()> {
        match token {
            Token::TagToken(tag) if tag.kind == StartTag => {
                let element = tag.name.as_ref();
                if element == "script" {
                    return TokenSinkResult::RawData(RawKind::ScriptData);
                }
                if element == "style" {
                    return TokenSinkResult::RawData(RawKind::Rawtext);
                }
                let attr = |key| {
                    tag.attrs
                        .iter()
                        .find(|item| item.name.local.as_ref() == key)
                        .map(|item| item.value.as_ref())
                        .unwrap_or("")
                };
                let has_class = |name| {
                    attr("class")
                        .split_ascii_whitespace()
                        .any(|class| class == name)
                };
                self.no_results |= has_class("no-results") || has_class("no-results__message");
                self.challenge |=
                    attr("id") == "challenge-form" || attr("action").contains("/anomaly.js");
                if let Some(capture) = &mut self.capture {
                    if capture.element == element {
                        capture.nesting += 1;
                    }
                } else if element == "a" && has_class("result__a") {
                    self.snippet_for = None;
                    if let Some(url) = result_url(attr("href")) {
                        self.capture = Some(Capture {
                            element: element.into(),
                            nesting: 1,
                            text: String::new(),
                            url: Some(url),
                        });
                    }
                } else if has_class("result__snippet") && self.snippet_for.is_some() {
                    self.capture = Some(Capture {
                        element: element.into(),
                        nesting: 1,
                        text: String::new(),
                        url: None,
                    });
                }
            }
            Token::TagToken(tag) if tag.kind == EndTag => {
                if let Some(capture) = &mut self.capture
                    && capture.element == tag.name.as_ref()
                {
                    capture.nesting -= 1;
                    if capture.nesting == 0
                        && let Some(capture) = self.capture.take()
                    {
                        self.finish(capture);
                    }
                }
            }
            Token::CharacterTokens(text) => {
                if let Some(capture) = &mut self.capture
                    && capture.text.len() < 2048
                {
                    capture.text.extend(text.chars().take(1024));
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

impl Results {
    fn finish(&mut self, capture: Capture) {
        let plain = capture
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if let Some(url) = capture.url {
            if !plain.is_empty()
                && self.links.len() < 10
                && !self.links.iter().any(|result| result.url == url)
            {
                self.snippet_for = Some(self.links.len());
                self.links.push(SearchResult {
                    title: plain,
                    url,
                    description: String::new(),
                });
            }
        } else if let Some(index) = self.snippet_for.take() {
            self.links[index].description = plain;
        }
    }
}

fn result_url(href: &str) -> Option<String> {
    if href.is_empty() || href.len() > 8192 {
        return None;
    }
    let base = Url::parse(SEARCH).ok()?;
    let mut url = base.join(href).ok()?;
    if matches!(
        url.host_str(),
        Some("duckduckgo.com" | "html.duckduckgo.com")
    ) && url.path() == "/l/"
    {
        let target = url.query_pairs().find(|(key, _)| key == "uddg")?.1;
        url = Url::parse(&target).ok()?;
    }
    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || matches!(
            url.host_str(),
            Some("duckduckgo.com" | "html.duckduckgo.com" | "links.duckduckgo.com")
        )
    {
        return None;
    }
    url.set_fragment(None);
    Some(url.into())
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn html_search_keeps_organic_urls_and_decodes_text_and_redirect_links() {
        let html = r#"
            <a class="result__a" href="//duckduckgo.com/y.js?ad=click">Sponsored</a>
            <h2><a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.test%2Fdoor%3Fid%3D5&amp;rut=x">Doors &amp; <b>Gates</b></a></h2>
            <a class="result__snippet" href="https://example.test/door">Recorded <strong>metal</strong> impact.</a>
            <a class="result__a" href="https://second.test/chime#sound">Chime</a>
        "#;
        let results = parse(html, 2).unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].url, "https://example.test/door?id=5");
        assert_eq!(results[0].title, "Doors & Gates");
        assert_eq!(results[0].description, "Recorded metal impact.");
        assert_eq!(results[1].url, "https://second.test/chime");
    }

    #[test]
    fn challenge_and_unknown_markup_are_not_empty_search_results() {
        assert!(parse(r#"<form id="challenge-form" action="/anomaly.js">"#, 5).is_err());
        assert!(parse("<html></html>", 5).is_err());
        assert!(
            parse(r#"<div class="no-results">No results.</div>"#, 5)
                .unwrap()
                .is_empty()
        );
    }
}
