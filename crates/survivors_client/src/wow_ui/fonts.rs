//! Shared glyph selection for synchronous FrameXML metrics and GPU rasterization.
//! Keep the client's font for supported glyphs; read a local system CJK font
//! only for missing glyphs. No font files are copied into the game distribution.

use benilla_formats::Chain;
use fontdue::{Font, FontSettings};
use serde_json::{json, Value};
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
        let fallback = [r"C:\Windows\Fonts\msyh.ttc", r"C:\Windows\Fonts\simhei.ttf"]
            .into_iter()
            .find_map(|path| {
                let font =
                    Font::from_bytes(std::fs::read(path).ok()?, FontSettings::default()).ok()?;
                Some((path, font))
            });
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
            "selection":"original font when glyph exists; otherwise local system CJK font",
            "shared_measure_and_raster":true,
            "fallback_source":self.fallback.as_ref().map(|(path,_)|path),
            "fallback_glyphs":self.fallback_glyphs.iter().collect::<String>(),
            "missing_glyphs":self.missing_glyphs.iter().collect::<String>(),
            "redistributed_fonts":false
        })
    }
}
