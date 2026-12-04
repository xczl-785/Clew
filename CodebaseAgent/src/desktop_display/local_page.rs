//! Freeze the exact source document and a bounded set of declared local assets.
//! Discovery selects candidates, never authorizes a read or executes the page.
use super::external_file::{SnapshotBytes, display_name, read_exact_local, snapshot_id};
use crate::permissions::EffectivePermissions;
use base64::{Engine, engine::general_purpose::STANDARD};
use cssparser::{Parser, Token as CssToken};
use html5ever::{
    tendril::StrTendril,
    tokenizer::{
        BufferQueue, Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, states::RawKind,
    },
};
use percent_encoding::percent_decode_str;
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
};
use url::Url;

// Reserve room for the private event envelope, whose other fields are bounded
// session/turn/request identities. Do not increase the shared 4 MiB protocol.
const MAX_TARGET_JSON_BYTES: usize = crate::app_server_client::wire::MAX_FRAME - 8 * 1024;
const MAX_ASSETS: usize = 24;
const MAX_REFERENCES: usize = 96;
const MAX_ASSET_READ_BYTES: usize = 16 * 1024 * 1024;
const MAX_IMAGE_SOURCE_BYTES: usize = 5 * 1024 * 1024;
const MAX_CSS_IMPORT_DEPTH: u8 = 3;
const MAX_CSS_BLOCK_DEPTH: usize = 64;
const MAX_REFERENCE_BYTES: usize = 4096;
const TOO_LARGE: &str = "local_page_too_large";
const UNSUPPORTED: &str = "local_page_format_unsupported";
const UNAVAILABLE: &str = "target_unavailable";
const CANCELLED: &str = "display_cancelled";

// A purely syntactic URL base. It is never loaded, sent or surfaced.
const VIRTUAL_BASE: &str = "https://local-page.invalid/snapshot/";

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Css,
    Image,
}

struct Reference {
    path: String,
    kind: Kind,
}

#[derive(Default, Serialize)]
struct Omissions {
    unavailable: u32,
    unsupported: u32,
    too_large: u32,
}

#[derive(Default)]
struct References {
    items: Vec<Reference>,
    omissions: Omissions,
}

impl References {
    fn push(&mut self, kind: Kind, text: &str) {
        if text.trim_ascii().is_empty() || text.trim_ascii().starts_with('#') {
            return;
        }
        if self.items.len() >= MAX_REFERENCES || text.len() > MAX_REFERENCE_BYTES {
            self.omissions.too_large += 1;
        } else {
            self.items.push(Reference {
                path: text.to_owned(),
                kind,
            });
        }
    }
}

pub(super) fn prepare(
    input: &str,
    permissions: &EffectivePermissions,
    is_current: impl Fn() -> bool,
) -> Result<Value, &'static str> {
    if !is_current() {
        return Err(CANCELLED);
    }
    let proposed = Path::new(input);
    let relative = !proposed.is_absolute();
    let path = if relative {
        if input.len() > MAX_REFERENCE_BYTES || !input.split('/').all(valid_segment) {
            return Err(UNAVAILABLE);
        }
        join_components(permissions.workspace(), input)
    } else {
        proposed.to_owned()
    };
    if !permissions.can_read(&path) {
        return Err(UNAVAILABLE);
    }
    let extension = path.extension().and_then(|ext| ext.to_str());
    if !extension
        .is_some_and(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
    {
        return Err(UNSUPPORTED);
    }
    let SnapshotBytes { canonical, bytes } = read_exact_local(
        &path,
        permissions,
        MAX_TARGET_JSON_BYTES,
        TOO_LARGE,
        &is_current,
        |actual| {
            if !relative || permissions.contains_workspace_path(actual) {
                Ok(())
            } else {
                Err(UNAVAILABLE)
            }
        },
    )
    .map_err(|code| {
        if code == TOO_LARGE || code == CANCELLED {
            code
        } else {
            UNAVAILABLE
        }
    })?;
    let root = canonical.parent().ok_or(UNAVAILABLE)?;
    let name = display_name(&path).ok_or(UNAVAILABLE)?;
    let html = text(bytes)?;
    let key = snapshot_id(&canonical);
    // Keep the original source, including inline scripts. This module never
    // evaluates it; only the independent desktop page surface can render it.
    let mut target = json!({"kind":"local_page","snapshot_id":key,"snapshot":{
        "name":name, "html":html, "assets":[], "omissions":Omissions::default()
    }});
    let mut encoded = serde_json::to_vec(&target).map_err(|_| TOO_LARGE)?.len();
    if encoded > MAX_TARGET_JSON_BYTES {
        return Err(TOO_LARGE);
    }

    let References {
        items,
        mut omissions,
    } = html_references(
        target["snapshot"]["html"]
            .as_str()
            .expect("UTF-8 source field"),
    );
    let mut queue: VecDeque<_> = items
        .into_iter()
        .map(|reference| (reference, None, 0))
        .collect();
    let mut seen = HashSet::new();
    let mut read_bytes_left = MAX_ASSET_READ_BYTES;
    let mut assets = Vec::new();

    while let Some((reference, base, depth)) = queue.pop_front() {
        if !is_current() {
            return Err(CANCELLED);
        }
        let Some(key) = resource_key(&reference.path, base.as_deref()) else {
            omissions.unsupported += 1;
            continue;
        };
        if !seen.insert((key.clone(), reference.kind)) {
            continue;
        }
        let Some(mime) = resource_mime(&key, reference.kind) else {
            omissions.unsupported += 1;
            continue;
        };
        if assets.len() == MAX_ASSETS || depth > MAX_CSS_IMPORT_DEPTH || read_bytes_left == 0 {
            omissions.too_large += 1;
            continue;
        }

        let asset_limit = if reference.kind == Kind::Css {
            // The encoded stylesheet must fit in one envelope even by itself.
            MAX_TARGET_JSON_BYTES / 4 * 3
        } else {
            MAX_IMAGE_SOURCE_BYTES
        };
        let path = join_components(root, &key);
        let bytes = match read_exact_local(
            &path,
            permissions,
            asset_limit.min(read_bytes_left),
            TOO_LARGE,
            &is_current,
            |actual| {
                if actual.starts_with(root)
                    && (!relative || permissions.contains_workspace_path(actual))
                {
                    Ok(())
                } else {
                    Err(UNAVAILABLE)
                }
            },
        ) {
            Ok(file) => file.bytes,
            Err(CANCELLED) => return Err(CANCELLED),
            Err(TOO_LARGE) => {
                omissions.too_large += 1;
                continue;
            }
            Err(_) => {
                omissions.unavailable += 1;
                continue;
            }
        };
        read_bytes_left -= bytes.len();

        let mut stylesheet = None;
        let (mime, data) = if reference.kind == Kind::Css {
            let Ok(css) = text(bytes) else {
                omissions.unsupported += 1;
                continue;
            };
            let data = STANDARD.encode(css.as_bytes());
            stylesheet = Some(css);
            (mime.to_owned(), data)
        } else if mime == "image/svg+xml" {
            // Bytes are served only to the isolated Chromium image decoder;
            // do not parse SVG as a page or follow references inside it.
            let Ok(svg) = text(bytes) else {
                omissions.unsupported += 1;
                continue;
            };
            (mime.to_owned(), STANDARD.encode(svg.as_bytes()))
        } else {
            let header: &[u8] = if mime == "image/png" {
                b"\x89PNG\r\n\x1a\n"
            } else {
                b"\xff\xd8\xff"
            };
            if !bytes.starts_with(header) {
                omissions.unsupported += 1;
                continue;
            }
            let image = match crate::user_image::PreparedUserImage::prepare(&bytes) {
                Ok(image) => image,
                Err(
                    crate::user_image::ImageError::OutputTooLarge
                    | crate::user_image::ImageError::InputTooLarge,
                ) => {
                    omissions.too_large += 1;
                    continue;
                }
                Err(_) => {
                    omissions.unsupported += 1;
                    continue;
                }
            };
            (
                image.reference().mime.clone(),
                STANDARD.encode(image.bytes()),
            )
        };
        let asset = json!({"path":key,"mime":mime,"data":data});
        let contribution = serde_json::to_vec(&asset).map_err(|_| TOO_LARGE)?.len() + 1;
        if encoded.saturating_add(contribution).saturating_add(32) > MAX_TARGET_JSON_BYTES {
            omissions.too_large += 1;
            continue;
        }
        encoded += contribution;
        assets.push(asset);

        // Never read assets of a stylesheet we did not include in this page.
        if let Some(css) = stylesheet {
            let mut nested = References::default();
            discover_css(&css, &mut nested);
            omissions.too_large += nested.omissions.too_large;
            for child in nested.items {
                if queue.len() + seen.len() >= MAX_REFERENCES {
                    omissions.too_large += 1;
                } else {
                    queue.push_back((child, Some(key.clone()), depth + 1));
                }
            }
        }
    }
    target["snapshot"]["assets"] = json!(assets);
    target["snapshot"]["omissions"] = json!(omissions);
    if serde_json::to_vec(&target).map_err(|_| TOO_LARGE)?.len() > MAX_TARGET_JSON_BYTES {
        return Err(TOO_LARGE);
    }
    if !is_current() {
        return Err(CANCELLED);
    }
    Ok(target)
}

fn text(bytes: Vec<u8>) -> Result<String, &'static str> {
    let text = String::from_utf8(bytes).map_err(|_| UNSUPPORTED)?;
    if text.contains('\0') {
        Err(UNSUPPORTED)
    } else {
        Ok(text)
    }
}

fn valid_segment(segment: &str) -> bool {
    !segment.is_empty()
        && !matches!(segment, "." | "..")
        && !segment.contains(['/', '\\', ':'])
        && !segment.chars().any(char::is_control)
}

fn join_components(root: &Path, relative: &str) -> PathBuf {
    let mut path = root.to_owned();
    path.extend(relative.split('/'));
    path
}

fn resource_key(source: &str, stylesheet: Option<&str>) -> Option<String> {
    let source = source.trim_ascii();
    if source.starts_with('/') || source.contains('\\') || source.chars().any(char::is_control) {
        return None;
    }
    let mut base = Url::parse(VIRTUAL_BASE).ok()?;
    if let Some(stylesheet) = stylesheet {
        base.path_segments_mut()
            .ok()?
            .pop_if_empty()
            .extend(stylesheet.split('/'));
    }
    // A relative reference may traverse up within the document root, but
    // reaching its parent is never allowed, even if URL normalization would
    // then reenter the synthetic base path.
    let mut depth = stylesheet.map_or(0, |path| path.bytes().filter(|b| *b == b'/').count());
    let path = source.split(['?', '#']).next()?;
    for segment in path.split('/') {
        let segment = percent_decode_str(segment).decode_utf8().ok()?;
        match segment.as_ref() {
            "." => {}
            ".." => depth = depth.checked_sub(1)?,
            name if valid_segment(name) => depth += 1,
            _ => return None,
        }
    }
    let joined = base.join(source).ok()?;
    // Full URLs and network-relative inputs never select files, even when they
    // happen to spell the same synthetic host.
    if Url::parse(source).is_ok() || joined.origin() != base.origin() {
        return None;
    }
    let relative = joined.path().strip_prefix("/snapshot/")?;
    let parts: Vec<_> = relative
        .split('/')
        .map(|part| {
            let decoded = percent_decode_str(part).decode_utf8().ok()?;
            valid_segment(&decoded).then_some(decoded)
        })
        .collect::<Option<_>>()?;
    Some(parts.join("/"))
}

fn resource_mime(key: &str, kind: Kind) -> Option<&'static str> {
    let ext = Path::new(key).extension()?.to_str()?.to_ascii_lowercase();
    match (kind, ext.as_str()) {
        (Kind::Css, "css") => Some("text/css"),
        (Kind::Image, "png") => Some("image/png"),
        (Kind::Image, "jpg" | "jpeg") => Some("image/jpeg"),
        (Kind::Image, "svg") => Some("image/svg+xml"),
        _ => None,
    }
}

#[derive(Default)]
struct HtmlDiscovery {
    found: References,
    style: Option<String>,
    templates: usize,
}

#[derive(Default)]
struct HtmlSink(RefCell<HtmlDiscovery>);

impl TokenSink for HtmlSink {
    type Handle = ();

    fn process_token(&self, token: Token, _: u64) -> TokenSinkResult<()> {
        let mut discovery = self.0.borrow_mut();
        match token {
            Token::CharacterTokens(chars) => {
                if let Some(style) = &mut discovery.style {
                    style.push_str(&chars);
                }
            }
            Token::TagToken(tag) if tag.kind == TagKind::EndTag => {
                if &*tag.name == "style"
                    && let Some(css) = discovery.style.take()
                {
                    discover_css(&css, &mut discovery.found);
                }
                if &*tag.name == "template" {
                    discovery.templates = discovery.templates.saturating_sub(1);
                }
            }
            Token::TagToken(tag) if tag.kind == TagKind::StartTag => {
                let name: &str = tag.name.as_ref();
                if name == "template" {
                    discovery.templates += 1;
                }
                if discovery.templates == 0 {
                    match name {
                        "link"
                            if attribute(&tag, "rel").is_some_and(|rel| {
                                rel.split_ascii_whitespace()
                                    .any(|s| s.eq_ignore_ascii_case("stylesheet"))
                            }) =>
                        {
                            if let Some(href) = attribute(&tag, "href") {
                                discovery.found.push(Kind::Css, href);
                            }
                        }
                        "img" => {
                            if let Some(src) = attribute(&tag, "src") {
                                discovery.found.push(Kind::Image, src);
                            }
                            if attribute(&tag, "srcset").is_some() {
                                discovery.found.omissions.unsupported += 1;
                            }
                        }
                        "script" if attribute(&tag, "src").is_some() => {
                            discovery.found.omissions.unsupported += 1;
                        }
                        "style" => discovery.style = Some(String::new()),
                        _ => {}
                    }
                    if let Some(style) = attribute(&tag, "style") {
                        discover_css(style, &mut discovery.found);
                    }
                }

                // Script/text contents are never treated as resource markup.
                match name {
                    "script" => return TokenSinkResult::RawData(RawKind::ScriptData),
                    "style" | "xmp" | "iframe" | "noembed" | "noframes" | "noscript" => {
                        return TokenSinkResult::RawData(RawKind::Rawtext);
                    }
                    "title" | "textarea" => return TokenSinkResult::RawData(RawKind::Rcdata),
                    "plaintext" => return TokenSinkResult::Plaintext,
                    _ => {}
                }
            }
            _ => {}
        }
        TokenSinkResult::Continue
    }
}

fn attribute<'a>(tag: &'a Tag, name: &str) -> Option<&'a str> {
    tag.attrs
        .iter()
        .find(|attribute| &*attribute.name.local == name)
        .map(|attribute| attribute.value.as_ref())
}

fn html_references(html: &str) -> References {
    let input = BufferQueue::default();
    input.push_back(StrTendril::from_slice(html));
    let tokenizer = Tokenizer::new(HtmlSink::default(), Default::default());
    let _ = tokenizer.feed(&input);
    tokenizer.end();
    let mut discovery = tokenizer.sink.0.into_inner();
    if let Some(css) = discovery.style.take() {
        discover_css(&css, &mut discovery.found);
    }
    discovery.found
}

fn discover_css(css: &str, refs: &mut References) {
    css_tokens(&mut Parser::new(css), refs, 0);
}

fn css_tokens(parser: &mut Parser<'_>, refs: &mut References, depth: usize) {
    if depth == MAX_CSS_BLOCK_DEPTH {
        refs.omissions.too_large += 1;
        return;
    }
    while let Ok(token) = parser.next().cloned() {
        match token {
            CssToken::AtKeyword(rule) if rule.eq_ignore_ascii_case("import") => {
                if let Ok(url) = parser.try_parse(|p| p.expect_url_or_string()) {
                    refs.push(Kind::Css, &url);
                }
            }
            CssToken::UnquotedUrl(url) => refs.push(Kind::Image, &url),
            CssToken::Function(name) if name.eq_ignore_ascii_case("url") => {
                let url: Result<_, cssparser::ParseError<()>> =
                    parser.parse_nested_block(|block| Ok(block.expect_string_cloned()?));
                if let Ok(url) = url {
                    refs.push(Kind::Image, &url);
                }
            }
            CssToken::Function(_)
            | CssToken::ParenthesisBlock
            | CssToken::SquareBracketBlock
            | CssToken::CurlyBracketBlock => {
                let _: Result<(), cssparser::ParseError<()>> = parser.parse_nested_block(|block| {
                    css_tokens(block, refs, depth + 1);
                    Ok(())
                });
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::PermissionSettings;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::{fs, path::PathBuf};

    #[test]
    fn discovery_ignores_text_and_inert_templates_and_keeps_static_css() {
        let html = r###"<!-- <img src=comment.png> -->
<script>const example = "<img src=example.png>";</script>
<textarea><img src=editor.png></textarea>
<template><img src=template.png></template>
<script src="external.js"></script>
<style>@import "css/theme.css"; .logo { background:url("icon.png"); }</style>
<img style="background:url(fallback.png)" src="visible&amp;ready.png">"###;
        let found = html_references(html);
        let paths: Vec<_> = found.items.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "css/theme.css",
                "icon.png",
                "visible&ready.png",
                "fallback.png"
            ]
        );
        assert_eq!(found.omissions.unsupported, 1, "external script not frozen");
    }

    #[test]
    fn relative_assets_cannot_leave_and_reenter_the_document_root() {
        assert_eq!(
            resource_key("../images/logo.png?v=1", Some("css/theme.css")).as_deref(),
            Some("images/logo.png")
        );
        assert!(resource_key("../snapshot/logo.png", None).is_none());
        assert!(resource_key("../../snapshot/logo.png", Some("css/theme.css")).is_none());
    }

    const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z1D/HwAF/gJ+XplHqgAAAABJRU5ErkJggg==";

    #[cfg(any(windows, target_os = "macos"))]
    struct Fixture {
        _temp: tempfile::TempDir,
        root: PathBuf,
        repo: PathBuf,
    }

    #[cfg(any(windows, target_os = "macos"))]
    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            #[cfg(windows)]
            let root = dunce::canonicalize(temp.path()).unwrap();
            #[cfg(not(windows))]
            let root = temp.path().canonicalize().unwrap();
            let repo = root.join("repo");
            fs::create_dir(&repo).unwrap();
            Self {
                _temp: temp,
                root,
                repo,
            }
        }

        fn permissions(&self, denied: Vec<PathBuf>) -> EffectivePermissions {
            PermissionSettings {
                denied,
                ..Default::default()
            }
            .resolve(&self.repo, &[])
            .unwrap()
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn freezes_unicode_html_and_css_raster_references_from_a_workspace_document() {
        let fixture = Fixture::new();
        let dir = fixture.repo.join("报告");
        fs::create_dir_all(dir.join("css")).unwrap();
        fs::create_dir_all(dir.join("图")).unwrap();
        let html = r##"<!doctype html><title>实际预览</title>
<link rel="stylesheet" href="css/样式.css">
<img src="图/a&amp;b.png"><button id="toggle">筛选</button>
<script>document.querySelector("#toggle").onclick=()=>{document.title="已筛选";};</script>"##;
        fs::write(dir.join("网页.html"), html).unwrap();
        let css = r#"body { background-image: url("../图/a&b.png"); color: green; }"#;
        fs::write(dir.join("css/样式.css"), css).unwrap();
        fs::write(dir.join("图/a&b.png"), STANDARD.decode(PNG).unwrap()).unwrap();
        let result = prepare("报告/网页.html", &fixture.permissions(vec![]), || true).unwrap();
        assert_eq!(result["kind"], "local_page");
        assert_eq!(result["snapshot"]["name"], "网页.html");
        assert_eq!(result["snapshot"]["html"], html);
        let assets = result["snapshot"]["assets"].as_array().unwrap();
        assert_eq!(assets.len(), 2, "same asset has only one manifest entry");
        let css_asset = assets.iter().find(|row| row["mime"] == "text/css").unwrap();
        assert_eq!(css_asset["path"], "css/样式.css");
        assert_eq!(
            STANDARD
                .decode(css_asset["data"].as_str().unwrap())
                .unwrap(),
            css.as_bytes()
        );
        let image = assets
            .iter()
            .find(|row| row["mime"] == "image/png")
            .unwrap();
        assert_eq!(image["path"], "图/a&b.png");
        assert!(
            crate::user_image::PreparedUserImage::from_prepared(
                &STANDARD.decode(image["data"].as_str().unwrap()).unwrap()
            )
            .is_ok()
        );
        assert_eq!(
            result["snapshot"]["omissions"],
            serde_json::json!({
                "unavailable":0, "unsupported":0, "too_large":0
            })
        );
        assert!(
            !result
                .to_string()
                .contains(&fixture.root.display().to_string())
        );
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn external_exact_snapshot_classifies_denied_bad_and_unrelated_assets() {
        let fixture = Fixture::new();
        let folder = fixture.root.join("reports");
        fs::create_dir(&folder).unwrap();
        let report = folder.join("single report.htm");
        fs::write(
            &report,
            concat!(
                "<link rel=stylesheet href=ok.css><link rel=stylesheet href=blocked.css>",
                "<img src=broken.png><img src=../outside.png>"
            ),
        )
        .unwrap();
        fs::write(folder.join("ok.css"), "body{color:black}").unwrap();
        let blocked = folder.join("blocked.css");
        fs::write(&blocked, "/* private fixture CSS */").unwrap();
        fs::write(folder.join("broken.png"), "not raster").unwrap();
        fs::write(
            fixture.root.join("outside.png"),
            STANDARD.decode(PNG).unwrap(),
        )
        .unwrap();
        let permissions = fixture.permissions(vec![blocked]);
        let result = prepare(report.to_str().unwrap(), &permissions, || true).unwrap();
        assert_eq!(result["snapshot"]["assets"].as_array().unwrap().len(), 1);
        assert_eq!(
            result["snapshot"]["omissions"],
            serde_json::json!({
                "unavailable":1, "unsupported":2, "too_large":0
            })
        );
        assert!(!result.to_string().contains("private fixture CSS"));
        assert_eq!(
            prepare(
                report.to_str().unwrap(),
                &fixture.permissions(vec![report.clone()]),
                || true
            )
            .unwrap_err(),
            "target_unavailable"
        );
        assert_eq!(
            prepare(report.to_str().unwrap(), &permissions, || false).unwrap_err(),
            "display_cancelled"
        );
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn actual_serialized_frame_allows_large_ordinary_html_and_rejects_escaped_excess() {
        let fixture = Fixture::new();
        let file = fixture.repo.join("large.html");
        let html = format!(
            "<link rel=stylesheet href=main.css><link rel=stylesheet href=over-budget.css><p>{}</p>",
            "x".repeat(1_468_006)
        );
        fs::write(&file, &html).unwrap();
        let css = format!("/*{}*/ body {{ color: green }}", "x".repeat(280_000));
        fs::write(fixture.repo.join("main.css"), &css).unwrap();
        let over_budget = format!("/*{}*/", "x".repeat(2_750_000));
        fs::write(fixture.repo.join("over-budget.css"), &over_budget).unwrap();
        let result = prepare("large.html", &fixture.permissions(vec![]), || true).unwrap();
        assert_eq!(result["snapshot"]["html"], html.as_str());
        let assets = result["snapshot"]["assets"].as_array().unwrap();
        assert_eq!(assets.len(), 1);
        assert_eq!(assets[0]["path"], "main.css");
        assert_eq!(
            STANDARD
                .decode(assets[0]["data"].as_str().unwrap())
                .unwrap(),
            css.as_bytes()
        );
        assert_eq!(result["snapshot"]["omissions"]["too_large"], 1);
        assert!(
            serde_json::to_vec(&result).unwrap().len() < crate::app_server_client::wire::MAX_FRAME
        );
        fs::write(&file, "\t".repeat(3_000_000)).unwrap();
        assert_eq!(
            prepare("large.html", &fixture.permissions(vec![]), || true).unwrap_err(),
            "local_page_too_large"
        );
    }
}
