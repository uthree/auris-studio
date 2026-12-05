//! Extracts audio URLs and attributed metadata from bounded, static source pages.

use super::{check, get, http_url};
use html5ever::{
    tendril::StrTendril,
    tokenizer::{
        BufferQueue, EndTag, StartTag, Tag, Token, TokenSink, TokenSinkResult, Tokenizer,
        states::RawKind,
    },
};
use serde::Serialize;
use std::{io::Read, path::Path, sync::atomic::AtomicBool};
use url::Url;

const MAX_PAGE_BYTES: u64 = 1024 * 1024;
const MAX_LINKS: usize = 20;

pub(super) fn inspect_page(url: &str, cancelled: &AtomicBool) -> Result<String, String> {
    let (resolved, response) = get(url, cancelled)?;
    if !response.status().is_success() {
        return Err(format!("Source page HTTP {}", response.status()));
    }
    if response
        .headers()
        .get("content-type")
        .and_then(|header| header.to_str().ok())
        .is_some_and(|content_type| {
            let mime = content_type.split(';').next().unwrap_or_default().trim();
            !mime.eq_ignore_ascii_case("text/html")
                && !mime.eq_ignore_ascii_case("application/xhtml+xml")
        })
    {
        return Err(
            "Expected a source page with static HTML; use preview_url for a direct audio link"
                .into(),
        );
    }
    let mut body = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(MAX_PAGE_BYTES + 1)
        .read_to_end(&mut body)
        .map_err(|error| error.to_string())?;
    check(cancelled)?;
    if body.len() as u64 > MAX_PAGE_BYTES {
        return Err("Source page exceeds 1 MiB; supply the direct audio URL".into());
    }
    let page = parse_page(resolved, &String::from_utf8_lossy(&body));
    serde_json::to_string(&page).map_err(|error| error.to_string())
}

fn parse_page(url: Url, html: &str) -> Page {
    let mut input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(html));
    let mut tokenizer = Tokenizer::new(PageReader::new(url), Default::default());
    let _ = tokenizer.feed(&mut input);
    tokenizer.end();
    tokenizer.sink.finish()
}

#[derive(Serialize)]
struct Page {
    source_page: String,
    title: String,
    attribution: Option<String>,
    license: Option<String>,
    license_url: Option<String>,
    audio_links: Vec<String>,
    links_truncated: bool,
    note: &'static str,
}

struct PageReader {
    url: Url,
    base: Option<Url>,
    page: Page,
    title_text: String,
    in_title: bool,
    in_audio: bool,
    links: Vec<String>,
}

impl PageReader {
    fn new(url: Url) -> Self {
        let page = Page {
            source_page: url.to_string(),
            title: String::new(),
            attribution: None,
            license: None,
            license_url: None,
            audio_links: Vec::new(),
            links_truncated: false,
            note: "Static links and page-level attribution claims. Verify the selected asset's license on its source page; some links are previews.",
        };
        Self {
            url,
            base: None,
            page,
            title_text: String::new(),
            in_title: false,
            in_audio: false,
            links: Vec::new(),
        }
    }

    fn push_link(&mut self, url: &str) {
        if !url.trim().is_empty() && url.len() <= 8192 && !self.links.iter().any(|link| link == url)
        {
            if self.links.len() >= MAX_LINKS {
                self.page.links_truncated = true;
            } else {
                self.links.push(url.to_owned());
            }
        }
    }

    fn start(&mut self, tag: &Tag) -> TokenSinkResult<()> {
        let attr = |key: &str| {
            tag.attrs
                .iter()
                .find(|attribute| attribute.name.local.as_ref() == key)
                .map(|attribute| attribute.value.as_ref())
        };
        let audio_type = attr("type")
            .is_some_and(|value| value.trim().to_ascii_lowercase().starts_with("audio/"));
        match tag.name.as_ref() {
            "script" => return TokenSinkResult::RawData(RawKind::ScriptData),
            "style" | "xmp" | "iframe" | "noembed" | "noframes" => {
                return TokenSinkResult::RawData(RawKind::Rawtext);
            }
            "textarea" => return TokenSinkResult::RawData(RawKind::Rcdata),
            "title" => {
                self.in_title = true;
                return TokenSinkResult::RawData(RawKind::Rcdata);
            }
            "base" => {
                if self.base.is_none() {
                    self.base = attr("href").and_then(|href| join_url(&self.url, href));
                }
            }
            "audio" => {
                self.in_audio = true;
                if let Some(src) = attr("src") {
                    self.push_link(src);
                }
            }
            "source" => {
                if (self.in_audio || audio_type)
                    && let Some(src) = attr("src")
                {
                    self.push_link(src);
                }
            }
            "a" | "link" => {
                let Some(href) = attr("href") else {
                    return TokenSinkResult::Continue;
                };
                if attr("rel").is_some_and(|rel| {
                    rel.split_ascii_whitespace()
                        .any(|word| word.eq_ignore_ascii_case("license"))
                }) {
                    if self.page.license_url.is_none() {
                        self.page.license_url =
                            join_url(self.base.as_ref().unwrap_or(&self.url), href)
                                .map(String::from);
                    }
                } else if audio_type
                    || attr("download").is_some_and(audio_extension)
                    || join_url(self.base.as_ref().unwrap_or(&self.url), href)
                        .is_some_and(|url| audio_extension(url.path()))
                {
                    self.push_link(href);
                }
            }
            "meta" => {
                let Some(key) = attr("property").or_else(|| attr("name")) else {
                    return TokenSinkResult::Continue;
                };
                let Some(value) = attr("content")
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                else {
                    return TokenSinkResult::Continue;
                };
                match key.trim().to_ascii_lowercase().as_str() {
                    "og:audio"
                    | "og:audio:url"
                    | "og:audio:secure_url"
                    | "twitter:player:stream" => self.push_link(value),
                    "author" | "dc.creator" | "dcterms.creator"
                        if self.page.attribution.is_none() =>
                    {
                        self.page.attribution = Some(value.chars().take(512).collect())
                    }
                    "license" | "dc.rights" | "dcterms.license" if self.page.license.is_none() => {
                        self.page.license = Some(value.chars().take(512).collect())
                    }
                    "og:title" if self.page.title.is_empty() => {
                        self.page.title = value.chars().take(256).collect()
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }

    fn finish(mut self) -> Page {
        if self.page.title.is_empty() {
            self.page.title = self
                .title_text
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
        }
        let base = self.base.as_ref().unwrap_or(&self.url);
        for link in &self.links {
            if let Some(url) = join_url(base, link) {
                let url = String::from(url);
                if !self.page.audio_links.contains(&url) {
                    self.page.audio_links.push(url);
                }
            }
        }
        self.page
    }
}

impl TokenSink for PageReader {
    type Handle = ();

    fn process_token(&mut self, token: Token, _: u64) -> TokenSinkResult<()> {
        match token {
            Token::TagToken(tag) if tag.kind == StartTag => return self.start(&tag),
            Token::TagToken(tag) if tag.kind == EndTag => match tag.name.as_ref() {
                "title" => self.in_title = false,
                "audio" => self.in_audio = false,
                _ => {}
            },
            Token::CharacterTokens(text) if self.in_title && self.title_text.len() < 1024 => {
                self.title_text.extend(text.chars().take(256));
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn join_url(base: &Url, value: &str) -> Option<Url> {
    let mut url = base.join(value.trim()).ok()?;
    url.set_fragment(None);
    http_url(url.as_str()).ok()
}

fn audio_extension(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            auris_io::supported_extensions()
                .iter()
                .any(|accepted| ext.eq_ignore_ascii_case(accepted))
        })
}
