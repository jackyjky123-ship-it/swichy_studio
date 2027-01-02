//! Non-premultiplied color model, color spaces, CSS/HSB/HSL/OKLCH conversions,
//! and the 17-mode vector blend enum.

use crate::geom::{sanitize_f32, sanitize_f64};
use serde::{Deserialize, Serialize};
use std::f64::consts::PI;

/// Encoding color space of a [`Color`] value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColorSpace {
    #[default]
    Srgb,
    DisplayP3,
}

impl ColorSpace {
    pub fn is_srgb(&self) -> bool {
        matches!(self, Self::Srgb)
    }
}

/// Straight-alpha (non-premultiplied) RGBA color value.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
    #[serde(default, skip_serializing_if = "ColorSpace::is_srgb")]
    pub space: ColorSpace,
}

impl Default for Color {
    fn default() -> Self {
        Self::BLACK
    }
}

impl Color {
    pub const TRANSPARENT: Self = Self::from_rgba_f32(0.0, 0.0, 0.0, 0.0);
    pub const BLACK: Self = Self::from_rgba_f32(0.0, 0.0, 0.0, 1.0);
    pub const WHITE: Self = Self::from_rgba_f32(1.0, 1.0, 1.0, 1.0);

    pub const fn from_rgba_f32(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self {
            r,
            g,
            b,
            a,
            space: ColorSpace::Srgb,
        }
    }

    pub fn from_rgba_array(rgba: [f32; 4]) -> Self {
        let mut c = Self::from_rgba_f32(rgba[0], rgba[1], rgba[2], rgba[3]);
        c.sanitize();
        c
    }

    pub fn to_rgba_f32(self) -> [f32; 4] {
        [
            sanitize_f32(self.r, 0.0, 0.0, 1.0),
            sanitize_f32(self.g, 0.0, 0.0, 1.0),
            sanitize_f32(self.b, 0.0, 0.0, 1.0),
            sanitize_f32(self.a, 1.0, 0.0, 1.0),
        ]
    }

    pub fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self::from_rgba_f32(
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
            f32::from(a) / 255.0,
        )
    }

    pub fn to_rgba8(self) -> [u8; 4] {
        let [r, g, b, a] = self.to_rgba_f32();
        [
            (r * 255.0).round() as u8,
            (g * 255.0).round() as u8,
            (b * 255.0).round() as u8,
            (a * 255.0).round() as u8,
        ]
    }

    pub fn with_alpha(mut self, alpha: f32) -> Self {
        self.a = sanitize_f32(alpha, 1.0, 0.0, 1.0);
        self
    }

    pub fn sanitize(&mut self) {
        self.r = sanitize_f32(self.r, 0.0, 0.0, 1.0);
        self.g = sanitize_f32(self.g, 0.0, 0.0, 1.0);
        self.b = sanitize_f32(self.b, 0.0, 0.0, 1.0);
        self.a = sanitize_f32(self.a, 1.0, 0.0, 1.0);
    }

    pub fn sanitized(mut self) -> Self {
        self.sanitize();
        self
    }

    /// Linearly interpolate between two colors in encoded RGBA space.
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = sanitize_f32(t, 0.0, 0.0, 1.0);
        let a = self.to_rgba_f32();
        let b = other.to_rgba_f32();
        Self {
            r: a[0] + (b[0] - a[0]) * t,
            g: a[1] + (b[1] - a[1]) * t,
            b: a[2] + (b[2] - a[2]) * t,
            a: a[3] + (b[3] - a[3]) * t,
            space: self.space,
        }
    }

    /// Parse `#RGB`, `#RGBA`, `#RRGGBB`, or `#RRGGBBAA` hex notation.
    pub fn from_hex(input: &str) -> Option<Self> {
        let s = input.trim().strip_prefix('#').unwrap_or(input.trim());
        let hex_digit = |b: u8| -> Option<u8> {
            match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                b'A'..=b'F' => Some(b - b'A' + 10),
                _ => None,
            }
        };
        let bytes = s.as_bytes();
        match bytes.len() {
            3 | 4 => {
                let r = hex_digit(bytes[0])?;
                let g = hex_digit(bytes[1])?;
                let b = hex_digit(bytes[2])?;
                let a = if bytes.len() == 4 {
                    hex_digit(bytes[3])?
                } else {
                    15
                };
                Some(Self::from_rgba8(r * 17, g * 17, b * 17, a * 17))
            }
            6 | 8 => {
                let pair = |i: usize| -> Option<u8> {
                    Some((hex_digit(bytes[i])? << 4) | hex_digit(bytes[i + 1])?)
                };
                let r = pair(0)?;
                let g = pair(2)?;
                let b = pair(4)?;
                let a = if bytes.len() == 8 { pair(6)? } else { 255 };
                Some(Self::from_rgba8(r, g, b, a))
            }
            _ => None,
        }
    }

    /// Format as lowercase `#rrggbb` when opaque or `#rrggbbaa` when translucent.
    pub fn to_hex(self) -> String {
        let [r, g, b, a] = self.to_rgba8();
        if a == 255 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }

    /// Parse common CSS color notations: hex, `rgb()`, `rgba()`, `hsl()`, `hsla()`,
    /// `oklch()`, and basic named colors.
    pub fn parse_css(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return None;
        }
        if trimmed.starts_with('#') {
            return Self::from_hex(trimmed);
        }
        let lower = trimmed.to_ascii_lowercase();
        if let Some(named) = match lower.as_str() {
            "transparent" => Some(Self::TRANSPARENT),
            "black" => Some(Self::BLACK),
            "white" => Some(Self::WHITE),
            "red" => Some(Self::from_rgba8(255, 0, 0, 255)),
            "green" => Some(Self::from_rgba8(0, 128, 0, 255)),
            "lime" => Some(Self::from_rgba8(0, 255, 0, 255)),
            "blue" => Some(Self::from_rgba8(0, 0, 255, 255)),
            "yellow" => Some(Self::from_rgba8(255, 255, 0, 255)),
            "cyan" | "aqua" => Some(Self::from_rgba8(0, 255, 255, 255)),
            "magenta" | "fuchsia" => Some(Self::from_rgba8(255, 0, 255, 255)),
            "gray" | "grey" => Some(Self::from_rgba8(128, 128, 128, 255)),
            "orange" => Some(Self::from_rgba8(255, 165, 0, 255)),
            _ => None,
        } {
            return Some(named);
        }

        if let Some(inner) = strip_fn(&lower, "rgb(").or_else(|| strip_fn(&lower, "rgba(")) {
            let (channels, alpha) = split_css_args(inner)?;
            if channels.len() != 3 {
                return None;
            }
            let r = parse_rgb_component(channels[0])?;
            let g = parse_rgb_component(channels[1])?;
            let b = parse_rgb_component(channels[2])?;
            let a = match alpha {
                Some(tok) => parse_alpha(tok)?,
                None => 1.0,
            };
            return Some(Self::from_rgba_f32(r, g, b, a));
        }

        if let Some(inner) = strip_fn(&lower, "hsl(").or_else(|| strip_fn(&lower, "hsla(")) {
            let (channels, alpha) = split_css_args(inner)?;
            if channels.len() != 3 {
                return None;
            }
            let h = parse_angle_deg(channels[0])?;
            let s = parse_percent_unit(channels[1])?;
            let l = parse_percent_unit(channels[2])?;
            let a = match alpha {
                Some(tok) => parse_alpha(tok)?,
                None => 1.0,
            };
            return Some(Self::from_hsl(h, s, l, a));
        }

        if let Some(inner) = strip_fn(&lower, "oklch(") {
            let (channels, alpha) = split_css_args(inner)?;
            if channels.len() != 3 {
                return None;
            }
            let l = parse_unit_or_percent(channels[0])?;
            let c = channels[1].parse::<f32>().ok()?.max(0.0);
            let h = parse_angle_deg(channels[2])?;
            let a = match alpha {
                Some(tok) => parse_alpha(tok)?,
                None => 1.0,
            };
            return Some(Self::from_oklch(l, c, h, a));
        }

        // Bare hex fallback without leading '#'.
        Self::from_hex(trimmed)
    }

    /// Construct from HSB/HSV `(h_deg: 0..360, s: 0..1, b: 0..1, a: 0..1)`.
    pub fn from_hsb(h_deg: f32, s: f32, b: f32, a: f32) -> Self {
        let h = sanitize_f32(h_deg, 0.0, -36000.0, 36000.0).rem_euclid(360.0);
        let s = sanitize_f32(s, 0.0, 0.0, 1.0);
        let v = sanitize_f32(b, 0.0, 0.0, 1.0);
        let a = sanitize_f32(a, 1.0, 0.0, 1.0);
        let c = v * s;
        let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
        let m = v - c;
        let (rp, gp, bp) = match h {
            h if h < 60.0 => (c, x, 0.0),
            h if h < 120.0 => (x, c, 0.0),
            h if h < 180.0 => (0.0, c, x),
            h if h < 240.0 => (0.0, x, c),
            h if h < 300.0 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        Self::from_rgba_f32(rp + m, gp + m, bp + m, a)
    }

    /// Return `(h_deg: 0..360, s: 0..1, b: 0..1)` in HSB/HSV space.
    pub fn to_hsb(self) -> [f32; 3] {
        let [r, g, b, _] = self.to_rgba_f32();
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let h = compute_hue_deg(r, g, b, max, delta);
        let s = if max <= 1e-6 { 0.0 } else { delta / max };
        [h, s, max]
    }

    /// Construct from HSL `(h_deg: 0..360, s: 0..1, l: 0..1, a: 0..1)`.
    pub fn from_hsl(h_deg: f32, s: f32, l: f32, a: f32) -> Self {
        let h = sanitize_f32(h_deg, 0.0, -36000.0, 36000.0).rem_euclid(360.0);
        let s = sanitize_f32(s, 0.0, 0.0, 1.0);
        let l = sanitize_f32(l, 0.0, 0.0, 1.0);
        let a = sanitize_f32(a, 1.0, 0.0, 1.0);
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
        let m = l - c * 0.5;
        let (rp, gp, bp) = match h {
            h if h < 60.0 => (c, x, 0.0),
            h if h < 120.0 => (x, c, 0.0),
            h if h < 180.0 => (0.0, c, x),
            h if h < 240.0 => (0.0, x, c),
            h if h < 300.0 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        Self::from_rgba_f32(rp + m, gp + m, bp + m, a)
    }

    /// Return `(h_deg: 0..360, s: 0..1, l: 0..1)` in HSL space.
    pub fn to_hsl(self) -> [f32; 3] {
        let [r, g, b, _] = self.to_rgba_f32();
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;
        let l = (max + min) * 0.5;
        let s = if delta <= 1e-6 {
            0.0
        } else {
            delta / (1.0 - (2.0 * l - 1.0).abs()).max(1e-6)
        };
        let h = compute_hue_deg(r, g, b, max, delta);
        [h, s.clamp(0.0, 1.0), l]
    }

    /// Construct from OKLCH `(l: 0..1, c: >=0, h_deg: 0..360, a: 0..1)`, clamped to sRGB.
    pub fn from_oklch(l: f32, c: f32, h_deg: f32, a: f32) -> Self {
        let l = sanitize_f64(f64::from(l), 0.0, 0.0, 1.0);
        let c = sanitize_f64(f64::from(c), 0.0, 0.0, 0.5);
        let h = sanitize_f64(f64::from(h_deg), 0.0, -36000.0, 36000.0) * PI / 180.0;
        let oa = c * h.cos();
        let ob = c * h.sin();

        let l_ = l + 0.396_337_777_4 * oa + 0.215_803_757_3 * ob;
        let m_ = l - 0.105_561_345_8 * oa - 0.063_854_172_8 * ob;
        let s_ = l - 0.089_484_177_5 * oa - 1.291_485_548_0 * ob;

        let l3 = l_ * l_ * l_;
        let m3 = m_ * m_ * m_;
        let s3 = s_ * s_ * s_;

        let lr = 4.076_741_662_1 * l3 - 3.307_711_591_3 * m3 + 0.230_969_929_2 * s3;
        let lg = -1.268_438_004_6 * l3 + 2.609_757_401_1 * m3 - 0.341_319_396_5 * s3;
        let lb = -0.004_196_086_3 * l3 - 0.703_418_614_7 * m3 + 1.707_614_701_0 * s3;

        Self::from_rgba_f32(
            linear_to_srgb(lr) as f32,
            linear_to_srgb(lg) as f32,
            linear_to_srgb(lb) as f32,
            sanitize_f32(a, 1.0, 0.0, 1.0),
        )
    }

    /// Convert sRGB color into OKLCH `(l: 0..1, c: >=0, h_deg: 0..360)`.
    pub fn to_oklch(self) -> [f32; 3] {
        let [r, g, b, _] = self.to_rgba_f32();
        let lr = srgb_to_linear(f64::from(r));
        let lg = srgb_to_linear(f64::from(g));
        let lb = srgb_to_linear(f64::from(b));

        let l = (0.412_221_470_8 * lr + 0.536_332_536_3 * lg + 0.051_445_992_9 * lb).cbrt();
        let m = (0.211_903_498_2 * lr + 0.680_699_545_1 * lg + 0.107_396_956_6 * lb).cbrt();
        let s = (0.088_302_461_9 * lr + 0.281_718_837_6 * lg + 0.629_978_700_5 * lb).cbrt();

        let ol = 0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s;
        let oa = 1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s;
        let ob = 0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s;

        let c = (oa * oa + ob * ob).sqrt();
        let h = ob.atan2(oa).to_degrees().rem_euclid(360.0);
        [ol.clamp(0.0, 1.0) as f32, c.max(0.0) as f32, h as f32]
    }
}

fn compute_hue_deg(r: f32, g: f32, b: f32, max: f32, delta: f32) -> f32 {
    if delta <= 1e-6 {
        return 0.0;
    }
    let h = if (max - r).abs() <= 1e-6 {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if (max - g).abs() <= 1e-6 {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    h.rem_euclid(360.0)
}

fn srgb_to_linear(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(v: f64) -> f64 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn strip_fn<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    s.strip_prefix(prefix)?.strip_suffix(')')
}

fn split_css_args(inner: &str) -> Option<(Vec<&str>, Option<&str>)> {
    let (main, slash_alpha) = match inner.split_once('/') {
        Some((l, r)) => (l.trim(), Some(r.trim())),
        None => (inner.trim(), None),
    };
    let parts: Vec<&str> = if main.contains(',') {
        main.split(',').map(str::trim).filter(|p| !p.is_empty()).collect()
    } else {
        main.split_whitespace().collect()
    };
    if let Some(a) = slash_alpha {
        Some((parts, Some(a)))
    } else if parts.len() == 4 {
        Some((parts[..3].to_vec(), Some(parts[3])))
    } else {
        Some((parts, None))
    }
}

fn parse_rgb_component(tok: &str) -> Option<f32> {
    if let Some(pct) = tok.strip_suffix('%') {
        Some((pct.trim().parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0))
    } else {
        Some((tok.parse::<f32>().ok()? / 255.0).clamp(0.0, 1.0))
    }
}

fn parse_percent_unit(tok: &str) -> Option<f32> {
    let pct = tok.strip_suffix('%')?;
    Some((pct.trim().parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0))
}

fn parse_unit_or_percent(tok: &str) -> Option<f32> {
    if let Some(pct) = tok.strip_suffix('%') {
        Some((pct.trim().parse::<f32>().ok()? / 100.0).clamp(0.0, 1.0))
    } else {
        Some(tok.parse::<f32>().ok()?.clamp(0.0, 1.0))
    }
}

fn parse_alpha(tok: &str) -> Option<f32> {
    parse_unit_or_percent(tok)
}

fn parse_angle_deg(tok: &str) -> Option<f32> {
    if let Some(v) = tok.strip_suffix("deg") {
        v.trim().parse::<f32>().ok()
    } else if let Some(v) = tok.strip_suffix("rad") {
        Some(v.trim().parse::<f32>().ok()?.to_degrees())
    } else if let Some(v) = tok.strip_suffix("turn") {
        Some(v.trim().parse::<f32>().ok()? * 360.0)
    } else if let Some(v) = tok.strip_suffix("grad") {
        Some(v.trim().parse::<f32>().ok()? * 0.9)
    } else {
        tok.parse::<f32>().ok()
    }
}

/// Complete 17-mode vector layer and paint compositing blend modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorBlendMode {
    PassThrough,
    #[default]
    Normal,
    Darken,
    Multiply,
    ColorBurn,
    Lighten,
    Screen,
    ColorDodge,
    Overlay,
    SoftLight,
    HardLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl VectorBlendMode {
    pub const ALL: [Self; 17] = [
        Self::PassThrough,
        Self::Normal,
        Self::Darken,
        Self::Multiply,
        Self::ColorBurn,
        Self::Lighten,
        Self::Screen,
        Self::ColorDodge,
        Self::Overlay,
        Self::SoftLight,
        Self::HardLight,
        Self::Difference,
        Self::Exclusion,
        Self::Hue,
        Self::Saturation,
        Self::Color,
        Self::Luminosity,
    ];
}
