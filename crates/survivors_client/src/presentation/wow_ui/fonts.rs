//! Platform font-byte transport for Menilla's shared source UI text engine.
use menilla_assets::ui::source_text::{self, UiFontAtlas};
use std::path::Path;
pub(super) fn load(data: &Path) -> super::UiResult<UiFontAtlas> {
    #[cfg(not(target_arch = "wasm32"))]
    let fallback = [r"C:\Windows\Fonts\msyh.ttc", r"C:\Windows\Fonts\simhei.ttf"]
        .into_iter()
        .find_map(|p| std::fs::read(p).ok().map(|bytes| (p.to_owned(), bytes)));
    #[cfg(target_arch = "wasm32")]
    let fallback = Some((
        "browser shared CJK UI font (package or separate OFL fallback)".to_owned(),
        crate::web::UI_FONT
            .get()
            .ok_or("Browser UI font has not been installed")?
            .as_slice()
            .to_vec(),
    ));
    Ok(source_text::load_with_fallback(data, fallback)?)
}
