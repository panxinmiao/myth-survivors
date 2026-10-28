//! Font metrics are answered synchronously, as required by stock FrameXML Lua.
use super::fonts::FontBook;
use benilla_ui::script::{MeasureRequest, TextMeasure};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

pub(super) struct FontMeasurer {
    fonts: Rc<RefCell<FontBook>>,
    seam: Rc<Cell<f32>>,
}
impl FontMeasurer {
    pub fn new(fonts: Rc<RefCell<FontBook>>, seam: Rc<Cell<f32>>) -> Self {
        Self { fonts, seam }
    }
}
impl TextMeasure for FontMeasurer {
    fn measure(&mut self, req: &MeasureRequest) -> (f32, f32, f32) {
        let factor = (req.scale * self.seam.get()).max(0.001);
        let h = req
            .text_height
            .unwrap_or(req.height.unwrap_or(12.).min(32.));
        let px = (h * factor).round().max(2.);
        let path = req.font.as_deref().unwrap_or(r"Fonts\ARKai_T.TTF");
        let text = super::plain_text(&req.text);
        let advance = |c| {
            self.fonts
                .borrow_mut()
                .font(path, c)
                .map_or(0., |font| font.metrics(c, px).advance_width.ceil() + 1.)
        };
        let natural = text
            .lines()
            .map(|s| s.chars().map(advance).sum::<f32>())
            .fold(0., f32::max)
            / factor;
        let lines = rows(
            &text,
            req.wrap_width.map_or(f32::INFINITY, |w| w * factor),
            advance,
        );
        let count = if req.max_lines == 0 {
            lines.len()
        } else {
            lines.len().min(req.max_lines as usize)
        };
        let width = lines
            .iter()
            .take(count)
            .map(|s| s.chars().map(advance).sum::<f32>())
            .fold(0., f32::max)
            / factor;
        (
            width + req.shadow_x.max(0.),
            count as f32 * h + count.saturating_sub(1) as f32 * req.spacing,
            natural + req.shadow_x.max(0.),
        )
    }
}

/// Shared character wrapping for the metric and draw paths, including CJK text.
pub(super) fn rows(text: &str, width: f32, mut advance: impl FnMut(char) -> f32) -> Vec<String> {
    let mut result = Vec::new();
    for source in text.split('\n') {
        let mut line = String::new();
        let mut used = 0.;
        for c in source.chars() {
            let step = advance(c);
            if !line.is_empty() && used + step > width + 0.5 {
                result.push(std::mem::take(&mut line));
                used = 0.;
            }
            line.push(c);
            used += step;
        }
        result.push(line);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires the local original client MPQs and Windows CJK fonts"]
    fn original_client_cjk_metrics_match_raster() {
        use benilla_ui::script::Outline;
        use fontdue::{Font, FontSettings};
        use std::path::Path;

        let data = Path::new(r"Data");
        let path = r"Fonts\FRIZQT__.TTF";
        let chain = benilla_formats::Chain::open(data).unwrap();
        let original =
            Font::from_bytes(chain.read(path).unwrap(), FontSettings::default()).unwrap();
        assert_eq!(
            original.lookup_glyph_index('艾'),
            0,
            "fixture reproduces missing CJK"
        );
        let fonts = Rc::new(RefCell::new(FontBook::new(data).unwrap()));
        let mut measurer = FontMeasurer::new(fonts.clone(), Rc::new(Cell::new(1.5)));
        let text = "Myth · 艾尔文森林";
        let request = MeasureRequest {
            id: 0,
            font: Some(path.into()),
            height: Some(14.),
            text_height: None,
            wrap_width: None,
            outline: Outline::None,
            spacing: 0.,
            shadow_x: 0.,
            non_space_wrap: true,
            max_lines: 0,
            scale: 1.,
            text: text.into(),
            key: 0,
        };
        let (measured, height, natural) = measurer.measure(&request);
        let raster_width: f32 = text
            .chars()
            .map(|ch| {
                let mut book = fonts.borrow_mut();
                let font = book.font(path, ch).unwrap();
                assert_ne!(font.lookup_glyph_index(ch), 0, "missing glyph {ch}");
                let (metrics, bitmap) = font.rasterize(ch, 21.);
                if !ch.is_whitespace() {
                    assert!(bitmap.iter().any(|&a| a != 0), "empty glyph {ch}");
                }
                if ch == 'M' {
                    assert_eq!(
                        metrics.advance_width,
                        original.metrics(ch, 21.).advance_width,
                        "Latin glyphs retain the original client face"
                    );
                }
                metrics.advance_width.ceil() + 1.
            })
            .sum();
        assert!((measured * 1.5 - raster_width).abs() < 0.001);
        assert_eq!(measured, natural);
        assert_eq!(height, 14.);
        let stats = fonts.borrow().stats();
        assert!(
            stats["fallback_source"]
                .as_str()
                .unwrap()
                .contains("Windows")
        );
        for ch in "艾尔文森林".chars() {
            assert!(stats["fallback_glyphs"].as_str().unwrap().contains(ch));
        }
        assert_eq!(stats["missing_glyphs"], "");
    }
}
