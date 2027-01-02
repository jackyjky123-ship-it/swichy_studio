//! System font discovery, family/weight/style enumeration, variable-axis
//! inspection via `skrifa`, and deterministic script fallback chains
//! (`Latin -> Thai -> CJK -> Symbol -> Emoji`).

use anakot_core::TextFontStyle;
use cosmic_text::{fontdb, FontSystem, Style};
use skrifa::MetadataProvider;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

/// Broad script categories used for deterministic fallback resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontScript {
    Latin,
    Thai,
    Cjk,
    Arabic,
    Hebrew,
    Symbol,
    Emoji,
    Other,
}

/// Deterministic ordered fallback lists by script family.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FallbackChain {
    pub latin: Vec<String>,
    pub thai: Vec<String>,
    pub cjk: Vec<String>,
    pub arabic: Vec<String>,
    pub hebrew: Vec<String>,
    pub symbol: Vec<String>,
    pub emoji: Vec<String>,
}

impl FallbackChain {
    /// Returns the preferred family names for a given script category.
    pub fn families_for(&self, script: FontScript) -> &[String] {
        match script {
            FontScript::Latin | FontScript::Other => &self.latin,
            FontScript::Thai => &self.thai,
            FontScript::Cjk => &self.cjk,
            FontScript::Arabic => &self.arabic,
            FontScript::Hebrew => &self.hebrew,
            FontScript::Symbol => &self.symbol,
            FontScript::Emoji => &self.emoji,
        }
    }

    /// Flattened deterministic order: Latin -> Thai -> CJK -> Arabic -> Hebrew -> Symbol -> Emoji.
    pub fn ordered_all(&self) -> Vec<&str> {
        let mut out = Vec::new();
        for list in [
            &self.latin,
            &self.thai,
            &self.cjk,
            &self.arabic,
            &self.hebrew,
            &self.symbol,
            &self.emoji,
        ] {
            for fam in list {
                if !out.contains(&fam.as_str()) {
                    out.push(fam.as_str());
                }
            }
        }
        out
    }
}

/// Metadata for a single discovered font face.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFaceInfo {
    pub id: fontdb::ID,
    pub family: String,
    pub weight: u16,
    pub style: TextFontStyle,
    pub monospaced: bool,
    pub index: u32,
    pub post_script_name: String,
}

/// Aggregated family summary suitable for searchable font pickers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontFamilySummary {
    pub family: String,
    pub weights: Vec<u16>,
    pub styles: Vec<TextFontStyle>,
    pub monospaced: bool,
    pub has_variable_axes: bool,
}

/// OpenType variation axis descriptor extracted with `skrifa`.
#[derive(Debug, Clone, PartialEq)]
pub struct FontAxisInfo {
    pub tag: String,
    pub name: String,
    pub min_value: f32,
    pub default_value: f32,
    pub max_value: f32,
    pub hidden: bool,
}

/// System font catalog paired with a generation counter for cache invalidation.
/// Variable font axes (`fvar`) are probed lazily via `skrifa` and cached per face.
#[derive(Debug, Clone)]
pub struct FontCatalog {
    families: Vec<String>,
    summaries: Vec<FontFamilySummary>,
    faces: Vec<FontFaceInfo>,
    fallback_chain: FallbackChain,
    generation: u64,
    variable_flags_populated: bool,
    axes_cache: Arc<Mutex<HashMap<fontdb::ID, Vec<FontAxisInfo>>>>,
}

impl Default for FontCatalog {
    fn default() -> Self {
        Self {
            families: Vec::new(),
            summaries: Vec::new(),
            faces: Vec::new(),
            fallback_chain: FallbackChain::default(),
            generation: 1,
            variable_flags_populated: false,
            axes_cache: Arc::new(Mutex::new(HashMap::new())),
        }
    }
}

impl FontCatalog {
    /// Builds a catalog from an initialized `cosmic-text` [`FontSystem`].
    pub fn from_font_system(font_system: &FontSystem) -> Self {
        let mut catalog = Self::default();
        catalog.rebuild(font_system, 1);
        catalog
    }

    /// Refreshes catalog entries from `font_system`, incrementing `generation`.
    pub fn refresh(&mut self, font_system: &FontSystem) {
        let next_gen = self.generation.wrapping_add(1).max(1);
        self.rebuild(font_system, next_gen);
    }

    fn rebuild(&mut self, font_system: &FontSystem, generation: u64) {
        let db = font_system.db();
        let mut faces = Vec::new();
        let mut family_map: BTreeMap<String, FamilyAccumulator> = BTreeMap::new();

        for face in db.faces() {
            let weight = face.weight.0.clamp(100, 900);
            let style = match face.style {
                Style::Normal => TextFontStyle::Normal,
                Style::Italic => TextFontStyle::Italic,
                Style::Oblique => TextFontStyle::Oblique,
            };

            for (raw_name, _) in &face.families {
                let name = raw_name.trim();
                if name.is_empty() {
                    continue;
                }
                faces.push(FontFaceInfo {
                    id: face.id,
                    family: name.to_string(),
                    weight,
                    style,
                    monospaced: face.monospaced,
                    index: face.index,
                    post_script_name: face.post_script_name.clone(),
                });
                let key = name.to_ascii_lowercase();
                let entry = family_map
                    .entry(key)
                    .or_insert_with(|| FamilyAccumulator::new(name.to_string()));
                entry.weights.push(weight);
                if !entry.styles.contains(&style) {
                    entry.styles.push(style);
                }
                entry.monospaced |= face.monospaced;
            }
        }

        let mut summaries = Vec::with_capacity(family_map.len());
        let mut families = Vec::with_capacity(family_map.len());
        for mut acc in family_map.into_values() {
            acc.weights.sort_unstable();
            acc.weights.dedup();
            acc.styles.sort_by_key(|s| match s {
                TextFontStyle::Normal => 0u8,
                TextFontStyle::Italic => 1u8,
                TextFontStyle::Oblique => 2u8,
            });
            families.push(acc.canonical_name.clone());
            summaries.push(FontFamilySummary {
                family: acc.canonical_name,
                weights: acc.weights,
                styles: acc.styles,
                monospaced: acc.monospaced,
                has_variable_axes: acc.has_variable_axes,
            });
        }

        summaries.sort_by(|a, b| {
            a.family
                .to_ascii_lowercase()
                .cmp(&b.family.to_ascii_lowercase())
                .then_with(|| a.family.cmp(&b.family))
        });
        families.sort_by(|a, b| {
            a.to_ascii_lowercase()
                .cmp(&b.to_ascii_lowercase())
                .then_with(|| a.cmp(b))
        });
        families.dedup_by(|a, b| a.eq_ignore_ascii_case(b));

        let fallback_chain = build_fallback_chain(&families);

        self.families = families;
        self.summaries = summaries;
        self.faces = faces;
        self.fallback_chain = fallback_chain;
        self.generation = generation;
        self.variable_flags_populated = false;
        if let Ok(mut cache) = self.axes_cache.lock() {
            cache.clear();
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn families(&self) -> &[String] {
        &self.families
    }

    pub fn summaries(&self) -> &[FontFamilySummary] {
        &self.summaries
    }

    pub fn faces(&self) -> &[FontFaceInfo] {
        &self.faces
    }

    pub fn fallback_chain(&self) -> &FallbackChain {
        &self.fallback_chain
    }

    pub fn faces_for_family(&self, family: &str) -> Vec<&FontFaceInfo> {
        let needle = family.trim();
        self.faces
            .iter()
            .filter(|f| f.family.eq_ignore_ascii_case(needle))
            .collect()
    }

    /// Resolves a requested family name (exact case-insensitive match or generic alias).
    pub fn find_family(&self, requested: &str) -> Option<&str> {
        let needle = requested.trim();
        if needle.is_empty() {
            return None;
        }
        self.families
            .iter()
            .find(|f| f.eq_ignore_ascii_case(needle))
            .map(String::as_str)
    }

    /// Resolves the best available family from `primary`, `explicit_fallbacks`,
    /// and finally the deterministic fallback chain for scripts present in `text`.
    pub fn resolve_primary_family(
        &self,
        primary: &str,
        explicit_fallbacks: &[String],
        text: &str,
    ) -> Option<&str> {
        if let Some(found) = self.find_family(primary) {
            return Some(found);
        }
        for fb in explicit_fallbacks {
            if let Some(found) = self.find_family(fb) {
                return Some(found);
            }
        }
        for script in scripts_in_text(text) {
            if let Some(found) = self
                .fallback_chain
                .families_for(script)
                .iter()
                .find_map(|cand| self.find_family(cand))
            {
                return Some(found);
            }
        }
        self.fallback_chain
            .ordered_all()
            .into_iter()
            .next()
            .and_then(|cand| self.find_family(cand))
    }

    /// Builds a deduplicated, deterministic fallback list ordered
    /// `primary -> explicit_fallbacks -> scripts(text) -> Latin -> Thai -> CJK -> Symbol -> Emoji`.
    pub fn resolve_ordered_fallbacks(
        &self,
        primary: &str,
        explicit_fallbacks: &[String],
        text: &str,
    ) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut push_unique = |name: &str| {
            let trimmed = name.trim();
            if trimmed.is_empty() {
                return;
            }
            if !out.iter().any(|existing| existing.eq_ignore_ascii_case(trimmed)) {
                out.push(trimmed.to_string());
            }
        };

        if let Some(f) = self.find_family(primary) {
            push_unique(f);
        }
        for fb in explicit_fallbacks {
            if let Some(f) = self.find_family(fb) {
                push_unique(f);
            }
        }
        for script in scripts_in_text(text) {
            for cand in self.fallback_chain.families_for(script) {
                push_unique(cand);
            }
        }
        for cand in self.fallback_chain.ordered_all() {
            push_unique(cand);
        }
        out
    }

    /// Returns the first font face matching `ch` across preferred families and the
    /// deterministic fallback chain.
    pub fn fallback_font_for_char(
        &self,
        font_system: &FontSystem,
        ch: char,
        preferred_family: Option<&str>,
    ) -> Option<fontdb::ID> {
        let db = font_system.db();
        if let Some(fam) = preferred_family {
            if let Some(id) = find_face_covering_char(db, self.faces_for_family(fam), ch) {
                return Some(id);
            }
        }
        let script = classify_char_script(ch);
        for fam in self.fallback_chain.families_for(script) {
            if let Some(id) = find_face_covering_char(db, self.faces_for_family(fam), ch) {
                return Some(id);
            }
        }
        for fam in self.fallback_chain.ordered_all() {
            if let Some(id) = find_face_covering_char(db, self.faces_for_family(fam), ch) {
                return Some(id);
            }
        }
        None
    }

    /// Reads OpenType variable font axes (`fvar`) for a specific `fontdb::ID` via `skrifa`
    /// on demand, caching the result for subsequent queries.
    pub fn variable_axes(&self, font_system: &FontSystem, font_id: fontdb::ID) -> Vec<FontAxisInfo> {
        if let Ok(cache) = self.axes_cache.lock() {
            if let Some(cached) = cache.get(&font_id) {
                return cached.clone();
            }
        }
        let axes = read_variable_axes(font_system.db(), font_id);
        if let Ok(mut cache) = self.axes_cache.lock() {
            cache.insert(font_id, axes.clone());
        }
        axes
    }

    /// Reads variable font axes lazily for the first regular face belonging to `family`.
    pub fn variable_axes_for_family(
        &self,
        font_system: &FontSystem,
        family: &str,
    ) -> Vec<FontAxisInfo> {
        let mut matches = self.faces_for_family(family);
        matches.sort_by_key(|f| {
            let style_rank = if f.style == TextFontStyle::Normal { 0u16 } else { 1u16 };
            (style_rank, f.weight.abs_diff(400))
        });
        for face in matches {
            let axes = self.variable_axes(font_system, face.id);
            if !axes.is_empty() {
                return axes;
            }
        }
        Vec::new()
    }

    /// True once [`Self::populate_variable_axis_flags`] has run for the current generation.
    pub fn variable_flags_populated(&self) -> bool {
        self.variable_flags_populated
    }

    /// Probes and fills `summary.has_variable_axes` lazily for all families when a font
    /// picker needs variable-font badges. Cached until the next [`Self::refresh`].
    pub fn populate_variable_axis_flags(&mut self, font_system: &FontSystem) {
        if self.variable_flags_populated {
            return;
        }
        let db = font_system.db();
        for summary in &mut self.summaries {
            let mut has_any = false;
            for face in self
                .faces
                .iter()
                .filter(|f| f.family.eq_ignore_ascii_case(&summary.family))
            {
                let probed = {
                    if let Ok(cache) = self.axes_cache.lock() {
                        cache.get(&face.id).map(|v| !v.is_empty())
                    } else {
                        None
                    }
                };
                if let Some(flag) = probed {
                    if flag {
                        has_any = true;
                        break;
                    }
                } else if face_has_variable_axes(db, face.id) {
                    has_any = true;
                    break;
                }
            }
            summary.has_variable_axes = has_any;
        }
        self.variable_flags_populated = true;
    }
}

struct FamilyAccumulator {
    canonical_name: String,
    weights: Vec<u16>,
    styles: Vec<TextFontStyle>,
    monospaced: bool,
    has_variable_axes: bool,
}

impl FamilyAccumulator {
    fn new(canonical_name: String) -> Self {
        Self {
            canonical_name,
            weights: Vec::new(),
            styles: Vec::new(),
            monospaced: false,
            has_variable_axes: false,
        }
    }
}

/// Classifies a single Unicode scalar value into a fallback script bucket.
pub fn classify_char_script(ch: char) -> FontScript {
    let cp = ch as u32;
    if is_emoji_char(cp) {
        return FontScript::Emoji;
    }
    if (0x0E00..=0x0E7F).contains(&cp) {
        return FontScript::Thai;
    }
    if (0x0600..=0x06FF).contains(&cp)
        || (0x0750..=0x077F).contains(&cp)
        || (0x08A0..=0x08FF).contains(&cp)
        || (0xFB50..=0xFDFF).contains(&cp)
        || (0xFE70..=0xFEFF).contains(&cp)
    {
        return FontScript::Arabic;
    }
    if (0x0590..=0x05FF).contains(&cp) || (0xFB1D..=0xFB4F).contains(&cp) {
        return FontScript::Hebrew;
    }
    if (0x2E80..=0x9FFF).contains(&cp)
        || (0xAC00..=0xD7AF).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFF00..=0xFFEF).contains(&cp)
        || (0x20000..=0x2CEAF).contains(&cp)
    {
        return FontScript::Cjk;
    }
    if (0x2000..=0x2BFF).contains(&cp) || (0x1D400..=0x1D7FF).contains(&cp) {
        return FontScript::Symbol;
    }
    if ch.is_ascii() || (0x0080..=0x024F).contains(&cp) {
        return FontScript::Latin;
    }
    FontScript::Other
}

/// Lists scripts present in `text` in deterministic priority order:
/// Latin -> Thai -> CJK -> Arabic -> Hebrew -> Symbol -> Emoji.
pub fn scripts_in_text(text: &str) -> Vec<FontScript> {
    let mut has = [false; 7];
    for ch in text.chars() {
        match classify_char_script(ch) {
            FontScript::Latin | FontScript::Other => has[0] = true,
            FontScript::Thai => has[1] = true,
            FontScript::Cjk => has[2] = true,
            FontScript::Arabic => has[3] = true,
            FontScript::Hebrew => has[4] = true,
            FontScript::Symbol => has[5] = true,
            FontScript::Emoji => has[6] = true,
        }
    }
    let order = [
        FontScript::Latin,
        FontScript::Thai,
        FontScript::Cjk,
        FontScript::Arabic,
        FontScript::Hebrew,
        FontScript::Symbol,
        FontScript::Emoji,
    ];
    order
        .into_iter()
        .enumerate()
        .filter_map(|(i, s)| has[i].then_some(s))
        .collect()
}

fn is_emoji_char(cp: u32) -> bool {
    (0x1F000..=0x1FAFF).contains(&cp)
        || (0x2600..=0x27BF).contains(&cp)
        || (0xFE00..=0xFE0F).contains(&cp)
        || (0x1F1E6..=0x1F1FF).contains(&cp)
}

fn build_fallback_chain(available: &[String]) -> FallbackChain {
    let pick = |candidates: &[&str]| -> Vec<String> {
        let mut out = Vec::new();
        for cand in candidates {
            if let Some(found) = available.iter().find(|f| f.eq_ignore_ascii_case(cand)) {
                if !out.iter().any(|x: &String| x.eq_ignore_ascii_case(found)) {
                    out.push(found.clone());
                }
            }
        }
        out
    };

    FallbackChain {
        latin: pick(&[
            "Inter",
            "Noto Sans",
            "Liberation Sans",
            "DejaVu Sans",
            "Helvetica Neue",
            "Arial",
            "Segoe UI",
            "SF Pro Text",
            "FreeSans",
        ]),
        thai: pick(&[
            "Noto Sans Thai",
            "Noto Looped Thai",
            "Noto Sans Thai UI",
            "Thonburi",
            "Leelawadee UI",
            "Sarabun",
            "Garuda",
            "Loma",
            "Noto Serif Thai",
        ]),
        cjk: pick(&[
            "Noto Sans CJK SC",
            "Noto Sans CJK JP",
            "Noto Sans CJK TC",
            "Noto Sans CJK KR",
            "Noto Sans CJK HK",
            "PingFang SC",
            "Hiragino Sans",
            "Microsoft YaHei",
            "Malgun Gothic",
            "Noto Serif CJK SC",
            "Noto Serif CJK JP",
        ]),
        arabic: pick(&[
            "Noto Sans Arabic",
            "Noto Sans Arabic UI",
            "Noto Naskh Arabic",
            "DejaVu Sans",
            "Geeza Pro",
            "Tahoma",
        ]),
        hebrew: pick(&[
            "Noto Sans Hebrew",
            "Noto Rashi Hebrew",
            "DejaVu Sans",
            "Arial Hebrew",
        ]),
        symbol: pick(&[
            "Noto Sans Symbols",
            "Noto Sans Symbols2",
            "Symbola",
            "Noto Sans Math",
            "OpenSymbol",
            "DejaVu Sans",
            "Standard Symbols PS",
        ]),
        emoji: pick(&[
            "Noto Color Emoji",
            "Apple Color Emoji",
            "Segoe UI Emoji",
            "Twemoji Mozilla",
            "Symbola",
        ]),
    }
}

fn find_face_covering_char(
    db: &fontdb::Database,
    faces: Vec<&FontFaceInfo>,
    ch: char,
) -> Option<fontdb::ID> {
    for face in faces {
        let covered = db
            .with_face_data(face.id, |data, index| {
                skrifa::FontRef::from_index(data, index)
                    .ok()
                    .and_then(|font| font.charmap().map(ch))
                    .is_some()
            })
            .unwrap_or(false);
        if covered {
            return Some(face.id);
        }
    }
    None
}

fn face_has_variable_axes(db: &fontdb::Database, id: fontdb::ID) -> bool {
    db.with_face_data(id, |data, index| {
        skrifa::FontRef::from_index(data, index)
            .map(|font| !font.axes().is_empty())
            .unwrap_or(false)
    })
    .unwrap_or(false)
}

fn read_variable_axes(db: &fontdb::Database, id: fontdb::ID) -> Vec<FontAxisInfo> {
    db.with_face_data(id, |data, index| {
        let Ok(font) = skrifa::FontRef::from_index(data, index) else {
            return Vec::new();
        };
        font.axes()
            .iter()
            .map(|axis| {
                let tag_bytes = axis.tag().to_be_bytes();
                let tag = String::from_utf8_lossy(&tag_bytes).into_owned();
                let name = font
                    .localized_strings(axis.name_id())
                    .english_or_first()
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| tag.clone());
                FontAxisInfo {
                    tag,
                    name,
                    min_value: axis.min_value(),
                    default_value: axis.default_value(),
                    max_value: axis.max_value(),
                    hidden: axis.is_hidden(),
                }
            })
            .collect()
    })
    .unwrap_or_default()
}
