use std::{collections::BTreeSet, fmt};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FormatError {
    UnknownKey(String),
    MissingArgument(String),
    InvalidTemplate { byte: usize },
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownKey(key) => write!(f, "unknown text key: {key}"),
            Self::MissingArgument(key) => write!(f, "missing text argument: {key}"),
            Self::InvalidTemplate { byte } => write!(f, "invalid text placeholder at byte {byte}"),
        }
    }
}
impl std::error::Error for FormatError {}

fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|c| c == b'_' || c.is_ascii_alphabetic())
        && bytes.all(|c| c == b'_' || c.is_ascii_alphanumeric())
}

/// Extract named arguments. `{{` and `}}` are literal braces. Printf tokens
/// belong to their separate source formatter and are deliberately not parsed.
pub fn placeholder_names(template: &str) -> Result<BTreeSet<String>, FormatError> {
    let mut names = BTreeSet::new();
    scan(template, true, |name| {
        names.insert(name.to_owned());
        None
    })?;
    Ok(names)
}

fn scan<'a>(
    template: &str,
    strict: bool,
    mut value: impl FnMut(&str) -> Option<&'a str>,
) -> Result<String, FormatError> {
    let mut result = String::with_capacity(template.len());
    let mut index = 0;
    let bytes = template.as_bytes();
    while index < bytes.len() {
        let tail = &template[index..];
        let Some(relative) = tail.find(['{', '}']) else {
            result.push_str(tail);
            break;
        };
        result.push_str(&tail[..relative]);
        index += relative;
        let marker = bytes[index];
        if bytes.get(index + 1) == Some(&marker) {
            result.push(marker as char);
            index += 2;
            continue;
        }
        if marker == b'{' {
            if let Some(end) = template[index + 1..].find('}') {
                let end = index + 1 + end;
                let name = &template[index + 1..end];
                if valid_name(name) {
                    if let Some(inserted) = value(name) {
                        result.push_str(inserted);
                    } else {
                        result.push_str(&template[index..=end]);
                    }
                    index = end + 1;
                    continue;
                }
            }
        }
        if strict {
            return Err(FormatError::InvalidTemplate { byte: index });
        }
        result.push(marker as char);
        index += 1;
    }
    Ok(result)
}

/// Strict named formatting, with one scan of the original template. Inserted
/// player names and values are data: their braces are never parsed again.
/// Extra values are accepted so a shared snapshot projection can serve several
/// templates. Duplicate argument names retain legacy first-value precedence.
pub fn format_template(template: &str, values: &[(&str, String)]) -> Result<String, FormatError> {
    let names = placeholder_names(template)?;
    for name in names {
        if !values.iter().any(|(key, _)| *key == name) {
            return Err(FormatError::MissingArgument(name));
        }
    }
    scan(template, true, |name| {
        values
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, v)| v.as_str())
    })
}

/// Compatibility formatter for recovered source call sites. Unknown tokens
/// remain visible, but inserted values cannot recursively substitute a later
/// argument. New application copy should use strict `format`/`format_in`.
pub fn substitute(template: &str, values: &[(&str, String)]) -> String {
    scan(template, false, |name| {
        values
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, v)| v.as_str())
    })
    .expect("permissive template scanner cannot fail")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserted_names_cannot_replace_other_arguments_or_recurse() {
        let values = [("hero", "{damage}".into()), ("damage", "42".into())];
        assert_eq!(
            format_template("{hero}: {damage}", &values).unwrap(),
            "{damage}: 42"
        );
        assert_eq!(substitute("{hero}: {damage}", &values), "{damage}: 42");
    }

    #[test]
    fn strict_format_reports_missing_and_invalid_placeholders() {
        assert_eq!(
            format_template("{count} stacks", &[]),
            Err(FormatError::MissingArgument("count".into()))
        );
        assert!(matches!(
            format_template("{not closed", &[]),
            Err(FormatError::InvalidTemplate { .. })
        ));
        assert_eq!(
            substitute("{unknown}: {count}", &[("count", "2".into())]),
            "{unknown}: 2"
        );
    }

    #[test]
    fn braces_repetition_unicode_and_legacy_precedence_are_explicit() {
        let values = [("n", "3".into()), ("n", "9".into())];
        assert_eq!(format_template("{{{n}}}／{n}", &values).unwrap(), "{3}／3");
        assert_eq!(
            placeholder_names("{{name}} {n} {n}").unwrap(),
            BTreeSet::from(["n".into()])
        );
        assert_eq!(
            format_template(
                "名字 {name}，{n} 点",
                &[("name", "旅人".into()), ("n", "2".into())]
            )
            .unwrap(),
            "名字 旅人，2 点"
        );
    }
}
