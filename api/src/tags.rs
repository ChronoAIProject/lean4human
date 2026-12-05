use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(
    Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, ToSchema,
)]
#[serde(rename_all = "lowercase")]
pub(crate) enum TagCategory {
    Subject,
    Source,
    Form,
    Collection,
}

impl TagCategory {
    pub(crate) const ALL: [Self; 4] = [Self::Subject, Self::Source, Self::Form, Self::Collection];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Subject => "subject",
            Self::Source => "source",
            Self::Form => "form",
            Self::Collection => "collection",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tag {
    pub key: String,
    pub category: TagCategory,
    pub en: String,
    pub zh: String,
}

// Bilingual fallbacks for the subjects already used in the public catalog.
pub(crate) const LEGACY_LABELS: &[(&str, &str, TagCategory)] = &[
    ("Computer science", "计算机科学", TagCategory::Subject),
    ("Algorithms", "算法", TagCategory::Subject),
    ("Physics", "物理学", TagCategory::Subject),
    ("Kinematics", "运动学", TagCategory::Subject),
    ("Number theory", "数论", TagCategory::Subject),
    ("Arithmetic", "算术", TagCategory::Subject),
    ("Integration pilot", "集成试点", TagCategory::Collection),
];

impl Tag {
    pub(crate) fn from_subject(key: &str, english: Option<&str>, chinese: Option<&str>) -> Self {
        let known = LEGACY_LABELS
            .iter()
            .find(|(en, zh, _)| key == *en || key == *zh);
        let en = english.or(known.map(|entry| entry.0)).unwrap_or(key);
        Self {
            key: key.to_owned(),
            category: known.map_or(TagCategory::Subject, |entry| entry.2),
            en: en.to_owned(),
            zh: chinese
                .or(known.map(|entry| entry.1))
                .unwrap_or(en)
                .to_owned(),
        }
    }

    pub(crate) fn label(&self, locale: &str) -> &str {
        if locale == "zh" {
            &self.zh
        } else {
            &self.en
        }
    }

    pub(crate) fn legacy_subject(&self) -> bool {
        self.category == TagCategory::Subject
            || LEGACY_LABELS.iter().any(|(en, zh, category)| {
                self.category == *category
                    && (self.key == *en
                        || self.key == *zh
                        || self.key == en.to_ascii_lowercase().replace(' ', "-"))
            })
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(crate) struct TagKeyAlias {
    pub category: TagCategory,
    pub key: String,
    pub alias: String,
}

pub(crate) fn english_key(key: &str) -> Option<String> {
    if let Some((en, _, _)) = LEGACY_LABELS
        .iter()
        .find(|(en, zh, _)| *en == key || *zh == key)
    {
        return Some(en.to_ascii_lowercase().replace(' ', "-"));
    }
    let valid = key.len() <= crate::publishing::MAX_SUBJECT_BYTES
        && key.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && key.split('-').all(|word| {
            !word.is_empty()
                && word
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        });
    valid.then(|| key.to_owned())
}

fn legacy_digest(key: &str) -> String {
    use ring::digest::{digest, SHA256};
    digest(&SHA256, key.as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn legacy_key(key: &str, english_label: &str) -> String {
    english_key(key).unwrap_or_else(|| disambiguated_key(key, english_label))
}

pub(crate) fn disambiguated_key(key: &str, english_label: &str) -> String {
    // Preserve distinct old keys, even when different labels have the same English spelling.
    let english = english_label
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_ascii_lowercase();
    let stem = if english
        .as_bytes()
        .first()
        .is_some_and(u8::is_ascii_lowercase)
    {
        english
            .get(..english.len().min(96))
            .unwrap_or("legacy")
            .trim_end_matches('-')
    } else {
        "legacy"
    };
    format!("{stem}-{}", legacy_digest(key))
}

pub(crate) fn saved_key<'a>(raw: &'a str, aliases: &'a [TagKeyAlias]) -> &'a str {
    aliases
        .iter()
        .find(|item| item.alias == raw)
        .map_or(raw, |item| item.key.as_str())
}
