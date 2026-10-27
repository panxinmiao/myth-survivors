//! Game-local internationalization. The rule crate never depends on this crate.
//!
//! Explicit-locale functions are suitable for tests, exports and previews.
//! The application selects the current locale once when loading settings or
//! applying an accepted settings draft. Neither lookup nor formatting changes
//! gameplay state, identifiers, saved talent keys or simulation randomness.

mod catalog;
mod formatting;
mod locale;

pub use catalog::{
    application, application_in, content_key, content_name, content_name_in, diagnostics, format,
    format_in, lookup, lookup_in, source, source_in, text, text_in, try_content_name_in,
    validate_catalogs, CatalogIssue, ContentKind, DiagnosticSample, Diagnostics, Lookup,
    TextOrigin,
};
pub use formatting::{format_template, placeholder_names, substitute, FormatError};
pub use locale::{current_locale, set_locale, Locale, ParseLocaleError};

/// Auditable provenance of the complete source catalogs, separate from
/// application-authored copy and from any gameplay/data extraction.
pub fn source_provenance() -> serde_json::Value {
    serde_json::from_str(include_str!("../locales/source-provenance.json"))
        .expect("embedded source locale provenance")
}
