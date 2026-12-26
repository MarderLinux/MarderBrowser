//! Large fonts for letters that are rare. Only the letters that are needed are read and drawn.
use fontdue::Metrics;
use std::{path::PathBuf, sync::OnceLock};
use tiny_skia::{FillRule, Mask, PathBuilder, Transform};
use ttf_parser::{Face, OutlineBuilder};

pub struct Spare { pub path: PathBuf, pub bytes: OnceLock<Vec<u8>> }

struct Pen(PathBuilder);
impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) { self.0.move_to(x, y); }
    fn line_to(&mut self, x: f32, y: f32) { self.0.line_to(x, y); }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) { self.0.quad_to(a, b, x, y); }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) { self.0.cubic_to(a, b, c, d, x, y); }
    fn close(&mut self) { self.0.close(); }
}

impl Spare {
    fn face(&self) -> Option<Face<'_>> { Face::parse(self.bytes.get_or_init(|| std::fs::read(&self.path).unwrap_or_default()), 0).ok() }

    pub fn has(&self, c: char) -> bool { self.face().and_then(|f| f.glyph_index(c)).is_some() }

    /// The letter as a picture, None when the font has no lines for it.
    pub fn draw(&self, c: char, size: f32) -> Option<(Metrics, Vec<u8>)> {
        let face = self.face()?;
        let glyph = face.glyph_index(c)?;
        let scale = size / face.units_per_em() as f32;
        let mut metrics = Metrics { advance_width: face.glyph_hor_advance(glyph)? as f32 * scale, ..Metrics::default() };
        let mut pen = Pen(PathBuilder::new());
        let Some(_) = face.outline_glyph(glyph, &mut pen) else { return Some((metrics, Vec::new())); };
        let path = pen.0.finish()?;
        let b = path.bounds();
        let (left, low) = ((b.left() * scale).floor(), (b.top() * scale).floor());
        let (width, height) = ((b.right() * scale).ceil() - left, (b.bottom() * scale).ceil() - low);
        if !(1.0..=2048.0).contains(&width) || !(1.0..=2048.0).contains(&height) { return Some((metrics, Vec::new())); }
        let mut mask = Mask::new(width as u32, height as u32)?;
        // Fonts count upwards, pictures downwards
        mask.fill_path(&path, FillRule::Winding, true, Transform::from_row(scale, 0.0, 0.0, -scale, -left, low + height));
        (metrics.xmin, metrics.ymin, metrics.width, metrics.height) = (left as i32, low as i32, width as usize, height as usize);
        Some((metrics, mask.data().to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn missing_or_broken_fonts_have_no_letters() {
        let none = Spare { path: "does/not/exist.ttf".into(), bytes: OnceLock::new() };
        assert!(!none.has('a') && none.draw('a', 16.0).is_none());
        let broken = Spare { path: PathBuf::new(), bytes: OnceLock::from(vec![0, 1, 0, 0, 0, 9, 1, 2, 3]) };
        assert!(!broken.has('a'));
    }
    #[test] fn draws_letters_of_a_real_font() {
        let Some(path) = ["C:/Windows/Fonts/segoeui.ttf", "/usr/share/fonts/dejavu/DejaVuSans.ttf"].iter().find(|p| std::path::Path::new(p).exists()) else { return; };
        let font = Spare { path: path.into(), bytes: OnceLock::new() };
        let (m, dots) = font.draw('H', 40.0).unwrap();
        assert_eq!(dots.len(), m.width * m.height);
        assert!(m.ymin == 0 && (20..=32).contains(&m.height) && m.advance_width > m.width as f32 * 0.9, "{m:?}");
        // The left leg goes from the top to the bottom, the middle of the first row is empty
        assert!(dots[m.width + 2] > 200 && dots[(m.height - 2) * m.width + 2] > 200 && dots[m.width + m.width / 2] < 50);
        assert!(font.draw(' ', 40.0).unwrap().1.is_empty());
    }
}