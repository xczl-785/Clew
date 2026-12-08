//! Locale-independent message identity and explicit presentation snapshots.
use fluent_bundle::{FluentArgs, FluentResource, concurrent::FluentBundle};
use std::sync::{Arc, OnceLock};

#[derive(Debug, serde::Deserialize)]
pub struct LocaleDefinition {
    pub id: String,
    pub name: String,
    language: String,
    script: String,
    regions: Vec<String>,
    #[serde(rename = "default")]
    default_for_language: bool,
}

pub fn locales() -> &'static [LocaleDefinition] {
    static REGISTRY: OnceLock<Vec<LocaleDefinition>> = OnceLock::new();
    REGISTRY.get_or_init(|| {
        serde_json::from_str(include_str!("../../locales/manifest.json"))
            .expect("build-validated locale registry")
    })
}

struct Catalog {
    id: &'static str,
    bundle: FluentBundle<FluentResource>,
}
fn catalogs() -> &'static [Arc<Catalog>] {
    static CATALOGS: OnceLock<Vec<Arc<Catalog>>> = OnceLock::new();
    CATALOGS.get_or_init(|| {
        bundled_resources()
            .into_iter()
            .map(|(id, sources)| {
                let mut bundle = FluentBundle::new_concurrent(vec![
                    id.parse().expect("validated language identifier"),
                ]);
                // The supported scripts are LTR; terminal layout owns control handling.
                // RTL languages require a separate display-direction acceptance check.
                bundle.set_use_isolating(false);
                for source in sources {
                    let resource = FluentResource::try_new(source.to_owned())
                        .expect("build-validated Fluent syntax");
                    bundle
                        .add_resource(resource)
                        .expect("build-validated message identities");
                }
                Arc::new(Catalog { id, bundle })
            })
            .collect()
    })
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Text {
    Literal(String),
    Message(Message),
    Lines(Vec<Text>),
}
impl Default for Text {
    fn default() -> Self {
        Self::Literal(String::new())
    }
}
impl From<String> for Text {
    fn from(value: String) -> Self {
        Self::Literal(value)
    }
}
impl From<&str> for Text {
    fn from(value: &str) -> Self {
        Self::Literal(value.to_owned())
    }
}
impl From<Message> for Text {
    fn from(value: Message) -> Self {
        Self::Message(value)
    }
}
impl From<&Message> for Text {
    fn from(value: &Message) -> Self {
        Self::Message(value.clone())
    }
}
impl From<&String> for Text {
    fn from(value: &String) -> Self {
        Self::Literal(value.clone())
    }
}
impl From<&Text> for Text {
    fn from(value: &Text) -> Self {
        value.clone()
    }
}

impl Text {
    pub fn is_empty(&self) -> bool {
        matches!(self,Self::Literal(value) if value.is_empty())
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Argument {
    Text(Text),
    Number(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub(crate) key: &'static str,
    pub(crate) arguments: Vec<(&'static str, Argument)>,
}

impl Message {
    pub(crate) fn new(key: &'static str, arguments: Vec<(&'static str, Argument)>) -> Self {
        Self { key, arguments }
    }
    pub fn key(&self) -> &'static str {
        self.key
    }
}

#[derive(Clone)]
pub struct LocaleSnapshot {
    catalog: Arc<Catalog>,
    revision: u64,
}
impl std::fmt::Debug for LocaleSnapshot {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LocaleSnapshot")
            .field("locale", &self.id())
            .field("revision", &self.revision)
            .finish()
    }
}
impl LocaleSnapshot {
    pub fn new(locale: &str) -> Option<Self> {
        let id = match_locale(locale)?;
        catalogs()
            .iter()
            .find(|catalog| catalog.id == id)
            .map(|catalog| Self {
                catalog: catalog.clone(),
                revision: 0,
            })
    }
    pub fn id(&self) -> &'static str {
        self.catalog.id
    }
    pub fn revision(&self) -> u64 {
        self.revision
    }
    pub fn with_revision(mut self, revision: u64) -> Self {
        self.revision = revision;
        self
    }
    fn try_format(catalog: &Catalog, message: &Message) -> Option<String> {
        let mut args = FluentArgs::new();
        for (name, value) in &message.arguments {
            match value {
                Argument::Text(text) => {
                    args.set(*name, Self::try_text(catalog, text)?);
                }
                Argument::Number(number) => {
                    args.set(*name, *number);
                }
            }
        }
        let value = catalog.bundle.get_message(message.key)?.value()?;
        let mut errors = Vec::new();
        let text = catalog
            .bundle
            .format_pattern(value, Some(&args), &mut errors);
        errors.is_empty().then(|| text.into_owned())
    }
    fn try_text(catalog: &Catalog, text: &Text) -> Option<String> {
        match text {
            Text::Literal(text) => Some(text.clone()),
            Text::Message(message) => Self::try_format(catalog, message),
            Text::Lines(lines) => lines
                .iter()
                .map(|line| Self::try_text(catalog, line))
                .collect::<Option<Vec<_>>>()
                .map(|lines| lines.join("\n")),
        }
    }
    pub fn text(&self, text: &Text) -> String {
        match text {
            Text::Literal(text) => text.clone(),
            Text::Message(message) => self.format(message),
            Text::Lines(lines) => lines
                .iter()
                .map(|line| self.text(line))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }
    pub fn format(&self, message: &Message) -> String {
        if let Some(text) = Self::try_format(&self.catalog, message) {
            return text;
        }
        // No parameters are logged. A bad message cannot alter the underlying result.
        static REPORTED: OnceLock<
            std::sync::Mutex<std::collections::BTreeSet<(&'static str, &'static str)>>,
        > = OnceLock::new();
        let first = REPORTED
            .get_or_init(Default::default)
            .lock()
            .unwrap()
            .insert((self.id(), message.key));
        if first {
            tracing::warn!(target:"codebase_agent::i18n", locale = self.id(), key = message.key, reason="message_format_failed");
        }
        let english = catalogs()
            .iter()
            .find(|catalog| catalog.id == "en")
            .expect("required fallback catalog");
        Self::try_format(english, message)
            .or_else(|| Self::try_format(english, &messages::generic_display_error()))
            .unwrap_or_else(|| "Message unavailable (L10N).".to_owned())
    }
}

pub fn match_locale(locale: &str) -> Option<&'static str> {
    let normalized = locale
        .trim()
        .split('.')
        .next()?
        .split('@')
        .next()?
        .replace('_', "-");
    let tag: unic_langid::LanguageIdentifier = normalized.parse().ok()?;
    let registry = locales();
    if let Some(script) = tag.script {
        return registry
            .iter()
            .find(|item| item.language == tag.language.as_str() && item.script == script.as_str())
            .map(|item| item.id.as_str());
    }
    if let Some(region) = tag.region
        && let Some(item) = registry.iter().find(|item| {
            item.language == tag.language.as_str()
                && item.regions.iter().any(|value| value == region.as_str())
        })
    {
        return Some(item.id.as_str());
    }
    registry
        .iter()
        .find(|item| item.language == tag.language.as_str() && item.default_for_language)
        .map(|item| item.id.as_str())
}

include!(concat!(env!("OUT_DIR"), "/messages.rs"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_message_arguments_have_stable_named_meanings() {
        let locale = LocaleSnapshot::new("en").unwrap();
        let rendered = locale.format(&messages::approval_origin(
            "session-marker",
            "thread-marker",
        ));
        assert!(rendered.contains("Thread: thread-marker"));
        assert!(rendered.contains("Session: session-marker"));
    }
    #[test]
    fn locale_matching_respects_script_and_common_system_tags() {
        for (input, expected) in [
            ("zh_HK.UTF-8", "zh-Hant"),
            ("zh-CN", "zh-Hans"),
            ("zh-Hans-HK", "zh-Hans"),
            ("zh-Hant-CN", "zh-Hant"),
            ("en_GB.UTF-8", "en"),
            ("zh", "zh-Hans"),
        ] {
            assert_eq!(match_locale(input), Some(expected));
        }
        assert_eq!(match_locale("zh-Latn-TW"), None);
        assert_eq!(match_locale("not-a-locale"), None);
    }
    #[test]
    fn independent_snapshots_format_plural_and_do_not_translate_arguments() {
        let en = LocaleSnapshot::new("en").unwrap();
        let zh = LocaleSnapshot::new("zh-Hans").unwrap();
        let count = |n| messages::render_conversation_unread(n);
        assert_eq!(en.format(&count(1)), "[1 new message · Ctrl+End Latest]");
        assert_eq!(en.format(&count(2)), "[2 new messages · Ctrl+End Latest]");
        assert_eq!(zh.format(&count(2)), "[2 条新消息 · Ctrl+End 最新]");
        let text = Message::new(
            "settings-save-failed",
            vec![("reason", Argument::Text("{ $count } 原始错误".into()))],
        );
        assert!(en.format(&text).contains("{ $count } 原始错误"));
        assert_eq!(en.id(), "en");
    }
    #[test]
    fn every_declared_message_formats_in_each_locale_without_fallback() {
        let schema: serde_json::Value = serde_json::from_str(MESSAGE_SCHEMA_JSON).unwrap();
        for catalog in catalogs() {
            for (key, metadata) in schema.as_object().unwrap() {
                let key: &'static str = Box::leak(key.clone().into_boxed_str());
                let args = metadata["args"]
                    .as_object()
                    .unwrap()
                    .iter()
                    .map(|(name, kind)| {
                        let name: &'static str = Box::leak(name.clone().into_boxed_str());
                        let value = if kind == "number" {
                            Argument::Number(2)
                        } else {
                            Argument::Text("Example 中".into())
                        };
                        (name, value)
                    })
                    .collect();
                assert!(
                    LocaleSnapshot::try_format(catalog, &Message::new(key, args)).is_some(),
                    "{}:{key}",
                    catalog.id
                );
            }
        }
    }
    #[test]
    fn declared_short_labels_fit_their_terminal_column_budgets() {
        let schema: serde_json::Value = serde_json::from_str(MESSAGE_SCHEMA_JSON).unwrap();
        let mut failures = Vec::new();
        for catalog in catalogs() {
            for (key, metadata) in schema.as_object().unwrap() {
                let Some(budget) = metadata["max_columns"].as_u64() else {
                    continue;
                };
                if !metadata["args"].as_object().unwrap().is_empty() {
                    continue;
                }
                let key: &'static str = Box::leak(key.clone().into_boxed_str());
                let text = LocaleSnapshot::try_format(catalog, &Message::new(key, vec![])).unwrap();
                let width = unicode_width::UnicodeWidthStr::width(text.as_str());
                if width > budget as usize {
                    failures.push(format!("{}:{key}: {width}>{budget}: {text}", catalog.id));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
    #[test]
    fn unknown_message_falls_back_to_safe_product_text_and_never_exposes_arguments() {
        let text = LocaleSnapshot::new("zh-Hant")
            .unwrap()
            .format(&Message::new(
                "missing-message",
                vec![("secret", Argument::Text("private-input".into()))],
            ));
        assert!(!text.contains("private-input"));
        assert!(text.contains("L10N"));
    }
    #[test]
    fn expanded_pseudolocale_formats_every_message_without_touching_arguments() {
        use fluent_syntax::{ast, parser, serializer};
        fn expand(pattern: &mut ast::Pattern<String>) {
            for element in &mut pattern.elements {
                match element {
                    ast::PatternElement::TextElement { value } => {
                        *value = value
                            .replace('a', "áá")
                            .replace('e', "ëë")
                            .replace('o', "ôô")
                    }
                    ast::PatternElement::Placeable {
                        expression: ast::Expression::Select { variants, .. },
                    } => {
                        for variant in variants {
                            expand(&mut variant.value)
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut bundle = FluentBundle::new_concurrent(vec!["en-XA".parse().unwrap()]);
        bundle.set_use_isolating(false);
        for (_, sources) in bundled_resources()
            .into_iter()
            .filter(|(id, _)| *id == "en")
        {
            for source in sources {
                let mut resource = parser::parse(source.to_owned()).unwrap();
                for entry in &mut resource.body {
                    match entry {
                        ast::Entry::Message(message) => {
                            if let Some(value) = &mut message.value {
                                expand(value)
                            }
                        }
                        ast::Entry::Term(term) => expand(&mut term.value),
                        _ => {}
                    }
                }
                bundle
                    .add_resource(
                        FluentResource::try_new(serializer::serialize(&resource)).unwrap(),
                    )
                    .unwrap();
            }
        }
        let pseudo = Catalog {
            id: "en-XA",
            bundle,
        };
        let english = catalogs()
            .iter()
            .find(|catalog| catalog.id == "en")
            .unwrap();
        let schema: serde_json::Value = serde_json::from_str(MESSAGE_SCHEMA_JSON).unwrap();
        for (key, metadata) in schema.as_object().unwrap() {
            let mut markers = Vec::new();
            let args = metadata["args"]
                .as_object()
                .unwrap()
                .iter()
                .map(|(name, kind)| {
                    let name: &'static str = Box::leak(name.clone().into_boxed_str());
                    let value = if kind == "number" {
                        Argument::Number(2)
                    } else {
                        let marker = format!("ARGUMENT({name})原文");
                        markers.push(marker.clone());
                        Argument::Text(marker.into())
                    };
                    (name, value)
                })
                .collect();
            let key: &'static str = Box::leak(key.clone().into_boxed_str());
            let message = Message::new(key, args);
            let original =
                LocaleSnapshot::try_format(english, &message).unwrap_or_else(|| panic!("en:{key}"));
            let expanded = LocaleSnapshot::try_format(&pseudo, &message)
                .unwrap_or_else(|| panic!("pseudo:{key}"));

            // Variables used only as Fluent selectors do not appear in the output.
            for marker in markers {
                assert_eq!(
                    expanded.matches(&marker).count(),
                    original.matches(&marker).count(),
                    "{key}: {marker}"
                );
            }
        }
    }

    #[test]
    fn nested_product_text_is_rendered_late_in_the_selected_language() {
        let message = messages::settings_save_failed(messages::settings_conflict());
        let english = LocaleSnapshot::new("en").unwrap().format(&message);
        let traditional = LocaleSnapshot::new("zh-Hant").unwrap().format(&message);
        assert!(english.contains("Settings changed"));
        assert!(traditional.contains("其他執行個體"));
        assert!(!traditional.contains("Settings changed"));
    }
}
