//! Thin UI-facing formatting: catalog validation owns the schema, UI owns values.
pub(crate) use survivors_i18n::text;

pub(crate) fn format(key: &str, values: &[(&str, String)]) -> String {
    survivors_i18n::format(key, values).unwrap_or_else(|error| {
        eprintln!("localization_format_error key={key}: {error}");
        text(key).to_owned()
    })
}
