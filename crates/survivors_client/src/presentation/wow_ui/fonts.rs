//! Shared glyph selection for synchronous FrameXML metrics and GPU rasterization.
//! Keep the client's font for supported glyphs; read a local system CJK font
//! only for missing glyphs. Browser builds use the shared, preloaded CJK font;
//! their separate redistributable OFL fallback never depends on OS font paths.

use benilla_formats::Chain;
use fontdue::{Font, FontSettings};
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    path::Path,
};

pub(super) struct FontBook {
    chain: Chain,
    fonts: HashMap<String, Option<Font>>,
    fallback: Option<(&'static str, Font)>,
    fallback_glyphs: BTreeSet<char>,
    missing_glyphs: BTreeSet<char>,
}

impl FontBook {
    pub fn new(data: &Path) -> super::UiResult<Self> {
        #[cfg(not(target_arch = "wasm32"))]
        let fallback = [r"C:\Windows\Fonts\msyh.ttc", r"C:\Windows\Fonts\simhei.ttf"]
            .into_iter()
            .find_map(|path| {
                let font =
                    Font::from_bytes(std::fs::read(path).ok()?, FontSettings::default()).ok()?;
                Some((path, font))
            });
        #[cfg(target_arch = "wasm32")]
        let fallback = Some((
            "browser shared CJK UI font (package or separate OFL fallback)",
            Font::from_bytes(
                crate::web::UI_FONT
                    .get()
                    .ok_or("Browser UI font has not been installed")?
                    .as_slice(),
                FontSettings::default(),
            )
            .map_err(|error| format!("Invalid preloaded browser CJK font: {error}"))?,
        ));
        Ok(Self {
            chain: Chain::open(data)?,
            fonts: HashMap::new(),
            fallback,
            fallback_glyphs: BTreeSet::new(),
            missing_glyphs: BTreeSet::new(),
        })
    }

    pub fn font(&mut self, path: &str, ch: char) -> Option<&Font> {
        let key = path.replace('/', "\\").to_lowercase();
        if !self.fonts.contains_key(&key) {
            let font = [path, r"Fonts\ARKai_T.TTF", r"Fonts\FRIZQT__.TTF"]
                .into_iter()
                .find_map(|candidate| {
                    Font::from_bytes(self.chain.read(candidate).ok()?, FontSettings::default()).ok()
                });
            self.fonts.insert(key.clone(), font);
        }
        let original = self.fonts.get(&key).and_then(Option::as_ref);
        if original.is_some_and(|font| font.lookup_glyph_index(ch) != 0) {
            return original;
        }
        if let Some((_, font)) = &self.fallback {
            if font.lookup_glyph_index(ch) != 0 {
                self.fallback_glyphs.insert(ch);
                return Some(font);
            }
        }
        self.missing_glyphs.insert(ch);
        original
    }

    pub fn stats(&self) -> Value {
        json!({
            "selection":"original font when glyph exists; otherwise shared platform CJK fallback",
            "shared_measure_and_raster":true,
            "fallback_source":self.fallback.as_ref().map(|(path,_)|path),
            "fallback_glyphs":self.fallback_glyphs.iter().collect::<String>(),
            "missing_glyphs":self.missing_glyphs.iter().collect::<String>(),
            "redistributed_fonts":cfg!(target_arch = "wasm32")
        })
    }
}
