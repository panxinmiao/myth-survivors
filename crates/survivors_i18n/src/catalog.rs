use crate::{current_locale, format_template, placeholder_names, FormatError, Locale};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, OnceLock,
    },
};

type Messages = BTreeMap<String, String>;
const MISSING: &str = "[missing translation]";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TextOrigin {
    Exact,
    EnglishFallback,
    DefaultLocaleFallback,
    SourceKeyFallback,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lookup {
    pub text: &'static str,
    pub origin: TextOrigin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Domain {
    Source,
    Application,
}

impl Domain {
    const fn name(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Application => "application",
        }
    }
}

struct Pair {
    zh: Messages,
    en: Messages,
}

impl Pair {
    fn get(&self, locale: Locale) -> &Messages {
        match locale {
            Locale::ZhCn => &self.zh,
            Locale::EnUs => &self.en,
        }
    }
}

struct Catalogs {
    source: Pair,
    application: Pair,
}

impl Catalogs {
    fn pair(&self, domain: Domain) -> &Pair {
        match domain {
            Domain::Source => &self.source,
            Domain::Application => &self.application,
        }
    }

    fn resolve(&'static self, locale: Locale, domain: Domain, key: &str) -> Lookup {
        let pair = self.pair(domain);
        if let Some(value) = pair.get(locale).get(key) {
            return Lookup {
                text: value,
                origin: TextOrigin::Exact,
            };
        }
        if locale != Locale::EnUs {
            if let Some(value) = pair.en.get(key) {
                return Lookup {
                    text: value,
                    origin: TextOrigin::EnglishFallback,
                };
            }
        }
        if let Some((stored_key, value)) = pair.zh.get_key_value(key) {
            // Recovered prose keys are already the original English source.
            // Semantic keys such as "menu.resume" must never be shown as copy.
            let is_prose = key.contains(char::is_whitespace)
                || key.chars().next().is_some_and(char::is_uppercase);
            if domain == Domain::Source && locale == Locale::EnUs && is_prose {
                return Lookup {
                    text: stored_key,
                    origin: TextOrigin::SourceKeyFallback,
                };
            }
            return Lookup {
                text: value,
                origin: TextOrigin::DefaultLocaleFallback,
            };
        }
        Lookup {
            text: MISSING,
            origin: TextOrigin::Missing,
        }
    }

    /// Resolve priority and locale fallback without changing diagnostics. Both
    /// required lookups and optional content probes use this same policy.
    fn resolve_key(&'static self, locale: Locale, key: &str) -> (Domain, Lookup) {
        let domain =
            if self.application.zh.contains_key(key) || self.application.en.contains_key(key) {
                Domain::Application
            } else {
                Domain::Source
            };
        (domain, self.resolve(locale, domain, key))
    }
}

/// A content adapter can deliberately support a legacy label before its new
/// namespace is registered. An absent optional entry is not a failed required
/// message. Successful probes still pass through the ordinary observer,
/// including their actual locale-fallback origin.
fn optional_lookup_in(
    catalog: &'static Catalogs,
    locale: Locale,
    key: &str,
    observe: impl FnOnce(Domain, Lookup) -> Lookup,
) -> Option<Lookup> {
    let (domain, result) = catalog.resolve_key(locale, key);
    (result.origin != TextOrigin::Missing).then(|| observe(domain, result))
}

fn parse(value: &str) -> Messages {
    serde_json::from_str(value).expect("embedded text catalog")
}

fn merge(target: &mut Messages, input: &str) {
    for (key, value) in parse(input) {
        if let Some(previous) = target.insert(key.clone(), value.clone()) {
            assert_eq!(previous, value, "conflicting application locale key: {key}");
        }
    }
}

fn catalogs() -> &'static Catalogs {
    static CATALOGS: OnceLock<Catalogs> = OnceLock::new();
    CATALOGS.get_or_init(|| {
        let mut zh = parse(include_str!("../locales/application-zh-CN.json"));
        let mut en = parse(include_str!("../locales/application-en-US.json"));
        merge(&mut zh, include_str!("../locales/settings-zh-CN.json"));
        merge(&mut en, include_str!("../locales/settings-en-US.json"));
        merge(&mut zh, include_str!("../locales/menu-zh-CN.json"));
        merge(&mut en, include_str!("../locales/menu-en-US.json"));
        merge(&mut zh, include_str!("../locales/client-zh-CN.json"));
        merge(&mut en, include_str!("../locales/client-en-US.json"));
        Catalogs {
            source: Pair {
                zh: parse(include_str!("../locales/source-zh-CN.json")),
                en: parse(include_str!("../locales/source-en-US.json")),
            },
            application: Pair { zh, en },
        }
    })
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DiagnosticSample {
    pub locale: Locale,
    pub domain: &'static str,
    pub key: String,
    pub origin: TextOrigin,
}

#[derive(Clone, Debug)]
pub struct Diagnostics {
    pub lookups: u64,
    pub fallbacks: u64,
    pub missing: u64,
    pub samples: Vec<DiagnosticSample>,
    pub sample_limit_reached: bool,
}

static LOOKUPS: AtomicU64 = AtomicU64::new(0);
static FALLBACKS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static SAMPLES: Mutex<BTreeSet<DiagnosticSample>> = Mutex::new(BTreeSet::new());
const SAMPLE_LIMIT: usize = 128;

fn record(locale: Locale, domain: Domain, key: &str, result: Lookup) -> Lookup {
    LOOKUPS.fetch_add(1, Ordering::Relaxed);
    if result.origin != TextOrigin::Exact {
        if result.origin == TextOrigin::Missing {
            MISSES.fetch_add(1, Ordering::Relaxed);
        } else {
            FALLBACKS.fetch_add(1, Ordering::Relaxed);
        }
        if let Ok(mut samples) = SAMPLES.lock() {
            if samples.len() < SAMPLE_LIMIT {
                samples.insert(DiagnosticSample {
                    locale,
                    domain: domain.name(),
                    key: key.chars().take(256).collect(),
                    origin: result.origin,
                });
            }
        }
    }
    result
}

pub fn diagnostics() -> Diagnostics {
    let samples = SAMPLES
        .lock()
        .map(|s| s.iter().cloned().collect::<Vec<_>>())
        .unwrap_or_default();
    Diagnostics {
        lookups: LOOKUPS.load(Ordering::Relaxed),
        fallbacks: FALLBACKS.load(Ordering::Relaxed),
        missing: MISSES.load(Ordering::Relaxed),
        sample_limit_reached: samples.len() >= SAMPLE_LIMIT,
        samples,
    }
}

/// Application keys have priority over recovered source keys. Both catalogs are
/// immutable and parsed only once, independent of the selected locale.
pub fn lookup_in(locale: Locale, key: &str) -> Lookup {
    let (domain, result) = catalogs().resolve_key(locale, key);
    record(locale, domain, key, result)
}
pub fn lookup(key: &str) -> Lookup {
    lookup_in(current_locale(), key)
}
pub fn text_in(locale: Locale, key: &str) -> &'static str {
    lookup_in(locale, key).text
}
pub fn text(key: &str) -> &'static str {
    lookup(key).text
}
pub fn source_in(locale: Locale, key: &str) -> &'static str {
    record(
        locale,
        Domain::Source,
        key,
        catalogs().resolve(locale, Domain::Source, key),
    )
    .text
}
pub fn source(key: &str) -> &'static str {
    source_in(current_locale(), key)
}
pub fn application_in(locale: Locale, key: &str) -> &'static str {
    record(
        locale,
        Domain::Application,
        key,
        catalogs().resolve(locale, Domain::Application, key),
    )
    .text
}
pub fn application(key: &str) -> &'static str {
    application_in(current_locale(), key)
}

pub fn format_in(
    locale: Locale,
    key: &str,
    values: &[(&str, String)],
) -> Result<String, FormatError> {
    let resolved = lookup_in(locale, key);
    if resolved.origin == TextOrigin::Missing {
        return Err(FormatError::UnknownKey(key.to_owned()));
    }
    format_template(resolved.text, values)
}
pub fn format(key: &str, values: &[(&str, String)]) -> Result<String, FormatError> {
    format_in(current_locale(), key, values)
}

/// Stable content identity is separate from its displayed label. Talent, gear
/// and jewelry namespaces are reserved migration targets; absent entries are
/// explicit `None` through `try_content_name_in`, not guessed from a class or
/// translated by modifying the core source data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentKind {
    Class,
    Skill,
    Region,
    Enemy,
    Talent,
    Gear,
    Jewelry,
}

pub fn content_key(kind: ContentKind, stable_id: &str) -> String {
    match kind {
        ContentKind::Class => format!("class.{stable_id}.name"),
        ContentKind::Skill => format!("ability.{stable_id}.name"),
        ContentKind::Region => format!("zone.{stable_id}.name"),
        ContentKind::Enemy => format!("enemy.{stable_id}"),
        ContentKind::Talent => format!("talent.{stable_id}.name"),
        ContentKind::Gear => format!("gear.{stable_id}.name"),
        ContentKind::Jewelry => format!("jewelry.{stable_id}.name"),
    }
}
pub fn try_content_name_in(
    locale: Locale,
    kind: ContentKind,
    stable_id: &str,
) -> Option<&'static str> {
    let key = content_key(kind, stable_id);
    optional_lookup_in(catalogs(), locale, &key, |domain, result| {
        record(locale, domain, &key, result)
    })
    .map(|lookup| lookup.text)
}
pub fn content_name_in(locale: Locale, kind: ContentKind, stable_id: &str) -> &'static str {
    text_in(locale, &content_key(kind, stable_id))
}
pub fn content_name(kind: ContentKind, stable_id: &str) -> &'static str {
    content_name_in(current_locale(), kind, stable_id)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CatalogIssue {
    MissingTranslation {
        domain: &'static str,
        locale: Locale,
        key: String,
    },
    InvalidTemplate {
        domain: &'static str,
        locale: Locale,
        key: String,
        error: FormatError,
    },
    PlaceholderMismatch {
        domain: &'static str,
        key: String,
        zh: BTreeSet<String>,
        en: BTreeSet<String>,
    },
}

pub fn validate_catalogs() -> Vec<CatalogIssue> {
    let mut issues = Vec::new();
    for domain in [Domain::Source, Domain::Application] {
        let pair = catalogs().pair(domain);
        let keys: BTreeSet<&String> = pair.zh.keys().chain(pair.en.keys()).collect();
        for key in keys {
            let mut placeholders = Vec::new();
            for locale in Locale::ALL {
                if let Some(template) = pair.get(locale).get(key) {
                    match placeholder_names(template) {
                        Ok(names) => placeholders.push(names),
                        Err(error) => issues.push(CatalogIssue::InvalidTemplate {
                            domain: domain.name(),
                            locale,
                            key: key.clone(),
                            error,
                        }),
                    }
                } else {
                    issues.push(CatalogIssue::MissingTranslation {
                        domain: domain.name(),
                        locale,
                        key: key.clone(),
                    });
                }
            }
            if placeholders.len() == 2 && placeholders[0] != placeholders[1] {
                issues.push(CatalogIssue::PlaceholderMismatch {
                    domain: domain.name(),
                    key: key.clone(),
                    zh: placeholders[0].clone(),
                    en: placeholders[1].clone(),
                });
            }
        }
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_original_catalogs_and_application_templates_agree() {
        assert_eq!(catalogs().source.zh.len(), 2929);
        assert_eq!(catalogs().source.en.len(), 2929);
        assert!(validate_catalogs().is_empty(), "{:?}", validate_catalogs());
    }

    #[test]
    fn original_names_and_stable_content_ids_are_locale_independent() {
        assert_eq!(
            content_name_in(Locale::ZhCn, ContentKind::Class, "mage"),
            "法师"
        );
        assert_eq!(
            content_name_in(Locale::EnUs, ContentKind::Class, "mage"),
            "Mage"
        );
        assert_eq!(
            content_name_in(Locale::ZhCn, ContentKind::Skill, "fireball"),
            "火球术"
        );
        assert_eq!(
            content_name_in(Locale::EnUs, ContentKind::Skill, "fireball"),
            "Fireball"
        );
        assert_eq!(source_in(Locale::ZhCn, "menu.resume"), "继续");
        assert_eq!(source_in(Locale::EnUs, "menu.resume"), "Resume");
        assert_eq!(
            format_in(Locale::ZhCn, "LEVEL {n}", &[("n", "2".into())]).unwrap(),
            "等级 2"
        );
        assert_eq!(
            format_in(Locale::EnUs, "LEVEL {n}", &[("n", "2".into())]).unwrap(),
            "LEVEL 2"
        );
    }

    #[test]
    fn missing_keys_are_safe_and_auditable_without_interning_them() {
        assert_eq!(
            lookup_in(Locale::EnUs, "test.deliberately_missing").origin,
            TextOrigin::Missing
        );
        assert_eq!(text_in(Locale::ZhCn, "test.deliberately_missing"), MISSING);
        assert_eq!(
            format_in(Locale::EnUs, "test.deliberately_missing", &[]),
            Err(FormatError::UnknownKey("test.deliberately_missing".into()))
        );
        assert!(diagnostics()
            .samples
            .iter()
            .any(|s| s.key == "test.deliberately_missing"));
        assert_eq!(
            try_content_name_in(Locale::EnUs, ContentKind::Talent, "unregistered"),
            None
        );
    }

    #[test]
    fn fallback_order_is_explicit_for_incomplete_future_catalogs() {
        let c = Box::leak(Box::new(Catalogs {
            source: Pair {
                zh: BTreeMap::from([
                    ("Original prose".into(), "源文本".into()),
                    ("semantic.key".into(), "默认文字".into()),
                ]),
                en: BTreeMap::from([("english_only".into(), "English".into())]),
            },
            application: Pair {
                zh: BTreeMap::new(),
                en: BTreeMap::new(),
            },
        }));
        assert_eq!(
            c.resolve(Locale::ZhCn, Domain::Source, "english_only")
                .origin,
            TextOrigin::EnglishFallback
        );
        assert_eq!(
            c.resolve(Locale::EnUs, Domain::Source, "Original prose"),
            Lookup {
                text: "Original prose",
                origin: TextOrigin::SourceKeyFallback
            }
        );
        assert_eq!(
            c.resolve(Locale::EnUs, Domain::Source, "semantic.key")
                .origin,
            TextOrigin::DefaultLocaleFallback
        );
    }

    #[test]
    fn optional_content_misses_are_not_observed_but_translated_fallbacks_are() {
        let c = Box::leak(Box::new(Catalogs {
            source: Pair {
                zh: BTreeMap::from([("ability.test.name".into(), "源名称".into())]),
                en: BTreeMap::from([("ability.test.name".into(), "Source name".into())]),
            },
            application: Pair {
                zh: BTreeMap::new(),
                en: BTreeMap::from([("ability.test.name".into(), "Application name".into())]),
            },
        }));
        let mut observed = Vec::new();
        let missing_key = content_key(ContentKind::Gear, "not-yet-migrated");
        assert_eq!(
            optional_lookup_in(c, Locale::EnUs, &missing_key, |domain, result| {
                observed.push((domain, result.origin));
                result
            }),
            None
        );
        assert!(observed.is_empty());
        // Required resolution remains Missing, so its lookup wrapper will
        // still observe it. No process-global counters are reset or compared.
        assert_eq!(
            c.resolve_key(Locale::EnUs, &missing_key).1.origin,
            TextOrigin::Missing
        );

        let known_key = content_key(ContentKind::Skill, "test");
        let expected = c.resolve_key(Locale::ZhCn, &known_key);
        let translated = optional_lookup_in(c, Locale::ZhCn, &known_key, |domain, result| {
            observed.push((domain, result.origin));
            result
        })
        .unwrap();
        assert_eq!(translated, expected.1);
        assert_eq!(translated.text, "Application name");
        assert_eq!(
            observed,
            [(Domain::Application, TextOrigin::EnglishFallback)]
        );
    }
}
