//! Lengths, calculations and colors.

/// The window the page is laid out for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Media { pub width: f32, pub height: f32, pub dark: bool }
impl Default for Media {
    fn default() -> Self { Self { width: 1100.0, height: 800.0, dark: false } }
}

#[derive(Clone, Copy)]
pub(crate) struct Units { pub em: f32, pub root: f32, pub media: Media, pub percent: Option<f32> }

struct Calc<'a> { s: &'a [u8], i: usize, units: Units, depth: usize }

#[derive(Clone, Copy)]
struct Number { value: f32, plain: bool }

impl Calc<'_> {
    fn space(&mut self) { while self.s.get(self.i).is_some_and(|c| c.is_ascii_whitespace()) { self.i += 1; } }
    fn eat(&mut self, c: u8) -> bool {
        self.space();
        let hit = self.s.get(self.i) == Some(&c);
        if hit { self.i += 1; }
        hit
    }
    fn sum(&mut self) -> Option<Number> {
        let mut left = self.product()?;
        loop {
            let factor = if self.eat(b'+') { 1.0 } else if self.eat(b'-') { -1.0 } else { return Some(left); };
            let right = self.product()?;
            left = Number { value: left.value + factor * right.value, plain: left.plain && right.plain };
        }
    }
    fn product(&mut self) -> Option<Number> {
        let mut left = self.factor()?;
        loop {
            if self.eat(b'*') {
                let right = self.factor()?;
                left = Number { value: left.value * right.value, plain: left.plain && right.plain };
            } else if self.eat(b'/') {
                let right = self.factor()?;
                if right.value == 0.0 { return None; }
                left = Number { value: left.value / right.value, plain: left.plain && right.plain };
            } else { return Some(left); }
        }
    }
    fn list(&mut self) -> Option<Vec<Number>> {
        let mut out = vec![self.sum()?];
        while self.eat(b',') {
            if out.len() >= 16 { return None; }
            out.push(self.sum()?);
        }
        self.eat(b')').then_some(out)
    }
    fn factor(&mut self) -> Option<Number> {
        self.depth += 1;
        if self.depth > 256 { return None; }
        self.space();
        if self.eat(b'(') { let v = self.sum()?; return self.eat(b')').then_some(v); }
        let start = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'-') { self.i += 1; }
        if self.s.get(self.i) == Some(&b'(') {
            let name = &self.s[start..self.i];
            self.i += 1;
            let v = self.list()?;
            let plain = v.iter().all(|n| n.plain);
            let value = match (name, v.as_slice()) {
                (b"calc" | b"-webkit-calc" | b"-moz-calc", [a]) => a.value,
                (b"min", v) => v.iter().map(|n| n.value).fold(f32::INFINITY, f32::min),
                (b"max", v) => v.iter().map(|n| n.value).fold(f32::NEG_INFINITY, f32::max),
                (b"clamp", [low, v, high]) => v.value.min(high.value).max(low.value),
                _ => return None,
            };
            return Some(Number { value, plain });
        }
        self.i = start;
        self.number()
    }
    fn number(&mut self) -> Option<Number> {
        let start = self.i;
        if matches!(self.s.get(self.i), Some(b'+' | b'-')) { self.i += 1; }
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_digit() || *c == b'.') { self.i += 1; }
        if matches!(self.s.get(self.i), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(self.s.get(self.i + 1), Some(b'+' | b'-')));
            if self.s.get(self.i + 1 + sign).is_some_and(u8::is_ascii_digit) {
                self.i += 1 + sign;
                while self.s.get(self.i).is_some_and(u8::is_ascii_digit) { self.i += 1; }
            }
        }
        let value: f32 = std::str::from_utf8(&self.s[start..self.i]).ok()?.parse().ok()?;
        let unit = self.i;
        while self.s.get(self.i).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'%') { self.i += 1; }
        let Units { em, root, media, percent } = self.units;
        let factor = match &self.s[unit..self.i] {
            b"" => return value.is_finite().then_some(Number { value, plain: true }),
            b"px" => 1.0, b"em" => em, b"rem" => root, b"%" => percent? / 100.0,
            b"vw" | b"vi" | b"svw" | b"lvw" | b"dvw" | b"cqw" | b"cqi" => media.width / 100.0,
            b"vh" | b"vb" | b"svh" | b"lvh" | b"dvh" => media.height / 100.0,
            b"vmin" => media.width.min(media.height) / 100.0, b"vmax" => media.width.max(media.height) / 100.0,
            b"pt" => 96.0 / 72.0, b"pc" => 16.0, b"in" => 96.0, b"cm" => 96.0 / 2.54, b"mm" => 9.6 / 2.54, b"q" => 2.4 / 2.54,
            b"ch" | b"ex" => em * 0.5, b"lh" | b"rlh" => em * 1.4,
            _ => return None,
        };
        let value = value * factor;
        value.is_finite().then_some(Number { value, plain: false })
    }
}

/// A length in pixels. A number without a unit is only a length when it is 0.
pub(crate) fn pixels(value: &str, units: Units) -> Option<f32> {
    let number = calculate(value, units)?;
    (!number.plain || number.value == 0.0).then_some(number.value)
}

/// A number without a unit.
pub(crate) fn plain(value: &str, units: Units) -> Option<f32> {
    calculate(value, units).filter(|n| n.plain).map(|n| n.value)
}

fn calculate(value: &str, units: Units) -> Option<Number> {
    if value.len() > 1024 { return None; }
    let mut calc = Calc { s: value.as_bytes(), i: 0, units, depth: 0 };
    let number = calc.factor()?;
    calc.space();
    (calc.i == value.len() && number.value.is_finite()).then_some(number)
}

/// Splits at spaces or at the given character, but not inside of brackets and quotes.
pub(crate) fn split(value: &str, at: Option<char>) -> Vec<&str> {
    let (mut out, mut depth, mut quote, mut start) = (Vec::new(), 0usize, None, 0);
    for (i, c) in value.char_indices() {
        if let Some(q) = quote { if c == q { quote = None; } continue; }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth == 0 && at.map_or(c.is_whitespace(), |a| a == c) => {
                out.push(value[start..i].trim());
                start = i + c.len_utf8();
            }
            _ => {}
        }
        if out.len() >= 256 { return out; }
    }
    out.push(value[start..].trim());
    if at.is_none() { out.retain(|s| !s.is_empty()); }
    out
}

fn pack(r: f32, g: f32, b: f32) -> u32 {
    let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
    c(r) << 16 | c(g) << 8 | c(b)
}

fn from_hsl(h: f32, s: f32, l: f32) -> u32 {
    let a = s * l.min(1.0 - l);
    let f = |n: f32| { let k = (n + h / 30.0).rem_euclid(12.0); l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0) };
    pack(f(0.0), f(8.0), f(4.0))
}

fn from_oklab(l: f32, a: f32, b: f32) -> u32 {
    let x = (l + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let y = (l - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let z = (l - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    let gamma = |v: f32| if v <= 0.003_130_8 { 12.92 * v } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 };
    pack(gamma(4.076_741_7 * x - 3.307_711_6 * y + 0.230_969_94 * z),
        gamma(-1.268_438 * x + 2.609_757_4 * y - 0.341_319_4 * z),
        gamma(-0.004_196_086_3 * x - 0.703_418_6 * y + 1.707_614_7 * z))
}

/// A color and how opaque it is.
pub(crate) fn color(value: &str, current: u32) -> Option<(u32, f32)> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
        let long: String = match hex.len() {
            3 | 4 => hex.chars().flat_map(|c| [c, c]).collect(),
            6 | 8 => hex.into(),
            _ => return None,
        };
        let n = u32::from_str_radix(&long[..6], 16).ok()?;
        let alpha = if long.len() == 8 { u8::from_str_radix(&long[6..], 16).ok()? as f32 / 255.0 } else { 1.0 };
        return Some((n, alpha));
    }
    if let Some((name, args)) = v.strip_suffix(')').and_then(|v| v.split_once('(')) {
        if name == "light-dark" { return color(split(args, Some(',')).first()?, current); }
        let args = args.replace([',', '/'], " ");
        let args: Vec<&str> = args.split_whitespace().collect();
        if !(3..=4).contains(&args.len()) { return None; }
        let part = |i: usize, full: f32| -> Option<f32> {
            let a: &str = args[i];
            if a == "none" { return Some(0.0); }
            let v = if let Some(p) = a.strip_suffix('%') { p.parse::<f32>().ok()? / 100.0 * full }
                else { a.strip_suffix("deg").unwrap_or(a).parse::<f32>().ok()? };
            v.is_finite().then_some(v)
        };
        let alpha = if args.len() == 4 { part(3, 1.0)?.clamp(0.0, 1.0) } else { 1.0 };
        let c = match name {
            "rgb" | "rgba" => pack(part(0, 255.0)? / 255.0, part(1, 255.0)? / 255.0, part(2, 255.0)? / 255.0),
            "hsl" | "hsla" => from_hsl(part(0, 360.0)?, part(1, 100.0)?.clamp(0.0, 100.0) / 100.0, part(2, 100.0)?.clamp(0.0, 100.0) / 100.0),
            "oklab" => from_oklab(part(0, 1.0)?, part(1, 0.4)?, part(2, 0.4)?),
            "oklch" => { let (c, h) = (part(1, 0.4)?, part(2, 360.0)?.to_radians()); from_oklab(part(0, 1.0)?, c * h.cos(), c * h.sin()) }
            _ => return None,
        };
        return Some((c, alpha));
    }
    if v == "transparent" { return Some((0, 0.0)); }
    if v == "currentcolor" { return Some((current, 1.0)); }
    NAMES.binary_search_by_key(&v.as_str(), |(n, _)| n).ok().map(|i| (NAMES[i].1, 1.0))
}

/// Puts a color with transparency on the color below it.
pub(crate) fn over(color: u32, alpha: f32, below: u32) -> u32 {
    let mix = |shift: u32| {
        let (a, b) = ((color >> shift & 255) as f32, (below >> shift & 255) as f32);
        ((a * alpha + b * (1.0 - alpha)).round() as u32) << shift
    };
    mix(16) | mix(8) | mix(0)
}

const NAMES: [(&str, u32); 148] = [
    ("aliceblue", 0xf0f8ff), ("antiquewhite", 0xfaebd7), ("aqua", 0x00ffff), ("aquamarine", 0x7fffd4), ("azure", 0xf0ffff),
    ("beige", 0xf5f5dc), ("bisque", 0xffe4c4), ("black", 0x000000), ("blanchedalmond", 0xffebcd), ("blue", 0x0000ff),
    ("blueviolet", 0x8a2be2), ("brown", 0xa52a2a), ("burlywood", 0xdeb887), ("cadetblue", 0x5f9ea0), ("chartreuse", 0x7fff00),
    ("chocolate", 0xd2691e), ("coral", 0xff7f50), ("cornflowerblue", 0x6495ed), ("cornsilk", 0xfff8dc), ("crimson", 0xdc143c),
    ("cyan", 0x00ffff), ("darkblue", 0x00008b), ("darkcyan", 0x008b8b), ("darkgoldenrod", 0xb8860b), ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400), ("darkgrey", 0xa9a9a9), ("darkkhaki", 0xbdb76b), ("darkmagenta", 0x8b008b), ("darkolivegreen", 0x556b2f),
    ("darkorange", 0xff8c00), ("darkorchid", 0x9932cc), ("darkred", 0x8b0000), ("darksalmon", 0xe9967a), ("darkseagreen", 0x8fbc8f),
    ("darkslateblue", 0x483d8b), ("darkslategray", 0x2f4f4f), ("darkslategrey", 0x2f4f4f), ("darkturquoise", 0x00ced1), ("darkviolet", 0x9400d3),
    ("deeppink", 0xff1493), ("deepskyblue", 0x00bfff), ("dimgray", 0x696969), ("dimgrey", 0x696969), ("dodgerblue", 0x1e90ff),
    ("firebrick", 0xb22222), ("floralwhite", 0xfffaf0), ("forestgreen", 0x228b22), ("fuchsia", 0xff00ff), ("gainsboro", 0xdcdcdc),
    ("ghostwhite", 0xf8f8ff), ("gold", 0xffd700), ("goldenrod", 0xdaa520), ("gray", 0x808080), ("green", 0x008000),
    ("greenyellow", 0xadff2f), ("grey", 0x808080), ("honeydew", 0xf0fff0), ("hotpink", 0xff69b4), ("indianred", 0xcd5c5c),
    ("indigo", 0x4b0082), ("ivory", 0xfffff0), ("khaki", 0xf0e68c), ("lavender", 0xe6e6fa), ("lavenderblush", 0xfff0f5),
    ("lawngreen", 0x7cfc00), ("lemonchiffon", 0xfffacd), ("lightblue", 0xadd8e6), ("lightcoral", 0xf08080), ("lightcyan", 0xe0ffff),
    ("lightgoldenrodyellow", 0xfafad2), ("lightgray", 0xd3d3d3), ("lightgreen", 0x90ee90), ("lightgrey", 0xd3d3d3), ("lightpink", 0xffb6c1),
    ("lightsalmon", 0xffa07a), ("lightseagreen", 0x20b2aa), ("lightskyblue", 0x87cefa), ("lightslategray", 0x778899), ("lightslategrey", 0x778899),
    ("lightsteelblue", 0xb0c4de), ("lightyellow", 0xffffe0), ("lime", 0x00ff00), ("limegreen", 0x32cd32), ("linen", 0xfaf0e6),
    ("magenta", 0xff00ff), ("maroon", 0x800000), ("mediumaquamarine", 0x66cdaa), ("mediumblue", 0x0000cd), ("mediumorchid", 0xba55d3),
    ("mediumpurple", 0x9370db), ("mediumseagreen", 0x3cb371), ("mediumslateblue", 0x7b68ee), ("mediumspringgreen", 0x00fa9a), ("mediumturquoise", 0x48d1cc),
    ("mediumvioletred", 0xc71585), ("midnightblue", 0x191970), ("mintcream", 0xf5fffa), ("mistyrose", 0xffe4e1), ("moccasin", 0xffe4b5),
    ("navajowhite", 0xffdead), ("navy", 0x000080), ("oldlace", 0xfdf5e6), ("olive", 0x808000), ("olivedrab", 0x6b8e23),
    ("orange", 0xffa500), ("orangered", 0xff4500), ("orchid", 0xda70d6), ("palegoldenrod", 0xeee8aa), ("palegreen", 0x98fb98),
    ("paleturquoise", 0xafeeee), ("palevioletred", 0xdb7093), ("papayawhip", 0xffefd5), ("peachpuff", 0xffdab9), ("peru", 0xcd853f),
    ("pink", 0xffc0cb), ("plum", 0xdda0dd), ("powderblue", 0xb0e0e6), ("purple", 0x800080), ("rebeccapurple", 0x663399),
    ("red", 0xff0000), ("rosybrown", 0xbc8f8f), ("royalblue", 0x4169e1), ("saddlebrown", 0x8b4513), ("salmon", 0xfa8072),
    ("sandybrown", 0xf4a460), ("seagreen", 0x2e8b57), ("seashell", 0xfff5ee), ("sienna", 0xa0522d), ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb), ("slateblue", 0x6a5acd), ("slategray", 0x708090), ("slategrey", 0x708090), ("snow", 0xfffafa),
    ("springgreen", 0x00ff7f), ("steelblue", 0x4682b4), ("tan", 0xd2b48c), ("teal", 0x008080), ("thistle", 0xd8bfd8),
    ("tomato", 0xff6347), ("turquoise", 0x40e0d0), ("violet", 0xee82ee), ("wheat", 0xf5deb3), ("white", 0xffffff),
    ("whitesmoke", 0xf5f5f5), ("yellow", 0xffff00), ("yellowgreen", 0x9acd32),
];

#[cfg(test)]
mod tests {
    use super::*;
    fn units() -> Units { Units { em: 20.0, root: 16.0, media: Media::default(), percent: Some(200.0) } }
    #[test] fn lengths_and_calculations() {
        for (text, want) in [("0", 0.0), ("12px", 12.0), ("1.5em", 30.0), ("2rem", 32.0), ("50%", 100.0), ("10vw", 110.0), ("-3px", -3.0),
            ("calc(100% - 2 * 10px)", 180.0), ("calc((1rem + 4px) / 2)", 10.0), ("min(10px, 50%)", 10.0), ("clamp(1rem, 2vw, 20px)", 20.0), ("1e1px", 10.0)] {
            assert_eq!(pixels(text, units()), Some(want), "{text}");
        }
        for text in ["12", "px", "1px 2px", "calc(1px", "calc(1px / 0)", "NaNpx", "", "foo(1px)", "1parsec"] { assert_eq!(pixels(text, units()), None, "{text}"); }
        assert_eq!(pixels(&"(".repeat(1000), units()), None);
        assert_eq!(pixels(&"calc(".repeat(200), units()), None);
    }
    #[test] fn colors() {
        assert!(NAMES.windows(2).all(|w| w[0].0 < w[1].0));
        for (text, want) in [("#abc", 0xaabbcc), ("#A1B2C3", 0xa1b2c3), ("rgb(1,2,3)", 0x010203), ("rgb(10% 20% 30%)", 0x1a334d), ("hsl(120, 100%, 25%)", 0x008000),
            ("hsl(0deg 100% 50%)", 0xff0000), ("oklch(1 0 0)", 0xffffff), ("tomato", 0xff6347), ("currentColor", 7)] {
            assert_eq!(color(text, 7).map(|c| c.0), Some(want), "{text}");
        }
        assert_eq!(color("rgba(0,0,0,.5)", 0), Some((0, 0.5)));
        assert_eq!(color("transparent", 0), Some((0, 0.0)));
        for text in ["#ab", "#zzzzzz", "rgb(1,2)", "rgb(a,b,c)", "nocolor", "#ä1"] { assert_eq!(color(text, 0), None, "{text}"); }
        assert_eq!(over(0x000000, 0.5, 0xffffff), 0x808080);
    }
    #[test] fn splitting() {
        assert_eq!(split("1px solid rgb(1, 2, 3)", None), ["1px", "solid", "rgb(1, 2, 3)"]);
        assert_eq!(split("a, 'b, c', f(d, e)", Some(',')), ["a", "'b, c'", "f(d, e)"]);
    }
}
