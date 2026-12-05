use std::env;

use cairo::{Context as CairoContext, Format as CairoFormat, ImageSurface};
use cosmic_text::{
    fallback::Fallback, Attrs, Buffer, Color as TextColor, FamilyOwned, FontSystem, Metrics,
    Shaping, SwashCache,
};
use pango::prelude::*;
use pango::{
    glib::translate::{from_glib_full, from_glib_none, ToGlibPtr},
    EllipsizeMode, FontDescription, FontMap, Layout, WrapMode,
};
use unicode_script::Script;

use crate::{
    config::{BarConfig, Color, HoverStyle},
    layout::{compute_layout, BarLayout, ItemLayout, LayoutMetrics},
    modules::RenderModule,
};

const TEXT_HORIZONTAL_PADDING: i32 = 0;
const TEXT_LEFT_INSET: i32 = TEXT_HORIZONTAL_PADDING / 2;

#[cfg(test)]
fn text_horizontal_padding() -> i32 {
    TEXT_HORIZONTAL_PADDING
}

pub struct Renderer {
    backend: TextBackendImpl,
}

impl Renderer {
    pub fn new(config: &BarConfig) -> Self {
        Self {
            backend: TextBackendImpl::new(config),
        }
    }

    pub fn measure_text(&mut self, text: &str) -> i32 {
        self.backend.measure_text(text)
    }

    pub fn layout(
        &mut self,
        left: &[RenderModule],
        center: &[RenderModule],
        right: &[RenderModule],
        width: i32,
        config: &BarConfig,
    ) -> BarLayout {
        compute_layout(
            left,
            center,
            right,
            LayoutMetrics {
                width,
                height: config.height as i32,
                margin: config.margin,
                left_spacing: config.left_spacing.unwrap_or(config.spacing),
                center_spacing: config.center_spacing.unwrap_or(config.spacing),
                right_spacing: config.right_spacing.unwrap_or(config.spacing),
            },
            |text| self.backend.measure_text(text),
        )
    }

    pub fn draw(
        &mut self,
        pixels: &mut [u8],
        width: u32,
        height: u32,
        config: &BarConfig,
        layout: &BarLayout,
    ) {
        self.draw_with_hover(pixels, width, height, config, layout, None);
    }

    pub(crate) fn draw_with_hover(
        &mut self,
        pixels: &mut [u8],
        width: u32,
        height: u32,
        config: &BarConfig,
        layout: &BarLayout,
        hover: Option<(usize, HoverStyle)>,
    ) {
        fill(pixels, config.background);
        for item in &layout.items {
            let style = hover
                .filter(|(id, _)| *id == item.module_id)
                .map(|(_, style)| style);
            let background = match style {
                Some(style) if style.lighten > 0 => Some(
                    style
                        .background
                        .or(item.background)
                        .unwrap_or(config.background)
                        .lighten(style.lighten),
                ),
                _ => style.and_then(|s| s.background).or(item.background),
            };
            if let Some(background) = background {
                fill_item_rect(
                    pixels,
                    (width, height),
                    item,
                    (item.x, item.y, item.width, item.height),
                    background,
                );
            }
            self.backend.draw_text(
                pixels,
                (width, height),
                (
                    item.x + item.text_offset,
                    item.y,
                    item.text_width,
                    item.height,
                    item.scale_x,
                ),
                &item.text,
                item.text_width,
                style
                    .and_then(|s| s.foreground)
                    .or(item.foreground)
                    .unwrap_or(config.foreground)
                    .with_alpha_factor(item.alpha),
            );
            if let Some(underline) = style.and_then(|s| s.underline).or(item.underline) {
                let underline_inset = item.underline_inset.max(0).min(item.width / 2);
                fill_item_rect(
                    pixels,
                    (width, height),
                    item,
                    (
                        item.x + underline_inset,
                        item.y + item.height.saturating_sub(2),
                        item.width - underline_inset * 2,
                        item.underline_size,
                    ),
                    underline,
                );
            }
        }
    }
}

enum TextBackendImpl {
    Cosmic(Box<CosmicTextBackend>),
    Pango(Box<PangoTextBackend>),
}

impl TextBackendImpl {
    fn new(config: &BarConfig) -> Self {
        match env::var("RS_YAMBAR_TEXT_BACKEND")
            .ok()
            .as_deref()
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("cosmic") => Self::Cosmic(Box::new(CosmicTextBackend::new(config))),
            _ => Self::Pango(Box::new(PangoTextBackend::new(config))),
        }
    }

    fn measure_text(&mut self, text: &str) -> i32 {
        match self {
            Self::Cosmic(backend) => backend.measure_text(text),
            Self::Pango(backend) => backend.measure_text(text),
        }
    }

    fn draw_text(
        &mut self,
        pixels: &mut [u8],
        surface: (u32, u32),
        item: (i32, i32, i32, i32, f32),
        text: &str,
        text_width: i32,
        color: Color,
    ) {
        match self {
            Self::Cosmic(backend) => {
                backend.draw_text(pixels, surface, item, text, text_width, color)
            }
            Self::Pango(backend) => {
                backend.draw_text(pixels, surface, item, text, text_width, color)
            }
        }
    }
}

struct CosmicTextBackend {
    font_system: FontSystem,
    swash_cache: SwashCache,
    font_size: f32,
    line_height: f32,
    font_family: FamilyOwned,
}

impl CosmicTextBackend {
    fn new(config: &BarConfig) -> Self {
        let font_spec = config
            .font
            .first()
            .map(String::as_str)
            .unwrap_or("sans-serif:size=12");
        let (font_family, font_size) = parse_font_spec(font_spec);
        let line_height = (font_size * 1.25).max(font_size + 2.0).ceil();
        let fallback = ConfigFallback::new(config.font.iter().skip(1));
        let (locale, db) = FontSystem::new().into_locale_and_db();
        Self {
            font_system: FontSystem::new_with_locale_and_db_and_fallback(locale, db, fallback),
            swash_cache: SwashCache::new(),
            font_size,
            line_height,
            font_family,
        }
    }

    fn measure_text(&mut self, text: &str) -> i32 {
        let font_family = self.font_family.clone();
        let mut buffer = Buffer::new(
            &mut self.font_system,
            Metrics::new(self.font_size, self.line_height),
        );
        buffer.set_size(
            &mut self.font_system,
            Some(f32::MAX),
            Some(self.line_height),
        );
        let attrs = attrs_for_family(&font_family);
        buffer.set_text(&mut self.font_system, text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);
        let width = buffer
            .layout_runs()
            .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.x + glyph.w))
            .fold(0.0_f32, f32::max);
        width.ceil() as i32 + TEXT_HORIZONTAL_PADDING
    }

    fn draw_text(
        &mut self,
        pixels: &mut [u8],
        surface: (u32, u32),
        item: (i32, i32, i32, i32, f32),
        text: &str,
        text_width: i32,
        color: Color,
    ) {
        let (width, height) = surface;
        let (x, y, box_width, item_height, _scale_x) = item;
        let font_family = self.font_family.clone();
        let mut buffer = Buffer::new(
            &mut self.font_system,
            Metrics::new(self.font_size, self.line_height),
        );
        buffer.set_size(
            &mut self.font_system,
            Some(width as f32),
            Some(self.line_height),
        );
        let attrs = attrs_for_family(&font_family);
        buffer.set_text(&mut self.font_system, text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut self.font_system, false);
        let text_color = TextColor::rgba(color.r, color.g, color.b, color.a);
        let y_offset = y + ((item_height as f32 - self.line_height).max(0.0) / 2.0).round() as i32;
        let x_offset = x + ((box_width - text_width).max(0) / 2);
        buffer.draw(
            &mut self.font_system,
            &mut self.swash_cache,
            text_color,
            |gx, gy, _w, _h, glyph_color| {
                blend_pixel(
                    pixels,
                    width,
                    height,
                    x_offset + TEXT_LEFT_INSET + gx,
                    y_offset + gy,
                    glyph_color,
                );
            },
        );
    }
}

struct PangoTextBackend {
    measure_context: pango::Context,
    font_description: FontDescription,
}

impl PangoTextBackend {
    fn new(config: &BarConfig) -> Self {
        let font_map: FontMap = unsafe { from_glib_none(pango_cairo_font_map_get_default()) };
        let measure_context = font_map.create_context();

        let font_description = pango_font_description(&config.font);
        measure_context.set_font_description(Some(&font_description));

        Self {
            measure_context,
            font_description,
        }
    }

    fn measure_text(&mut self, text: &str) -> i32 {
        let layout = self.layout_for_context(&self.measure_context, text);
        let (_, logical) = layout.pixel_extents();
        logical.width() + TEXT_HORIZONTAL_PADDING
    }

    fn draw_text(
        &mut self,
        pixels: &mut [u8],
        surface: (u32, u32),
        item: (i32, i32, i32, i32, f32),
        text: &str,
        text_width: i32,
        color: Color,
    ) {
        let (width, height) = surface;
        let (x, y, box_width, item_height, scale_x) = item;
        let scale_x = scale_x.max(0.1);
        let stride = width as i32 * 4;
        let Ok(surface) = (unsafe {
            ImageSurface::create_for_data_unsafe(
                pixels.as_mut_ptr(),
                CairoFormat::ARgb32,
                width as i32,
                height as i32,
                stride,
            )
        }) else {
            return;
        };
        let Ok(ctx) = CairoContext::new(&surface) else {
            return;
        };
        let layout = unsafe { from_glib_full(pango_cairo_create_layout(ctx.to_raw_none())) };
        self.configure_layout(&layout, text);
        let (_, logical) = layout.pixel_extents();
        let x = x + ((box_width - text_width).max(0) / 2) + TEXT_LEFT_INSET;
        let y = y + ((item_height - logical.height()).max(0) / 2) - logical.y();
        ctx.set_source_rgba(
            f64::from(color.r) / 255.0,
            f64::from(color.g) / 255.0,
            f64::from(color.b) / 255.0,
            f64::from(color.a) / 255.0,
        );
        let _ = ctx.save();
        ctx.translate(f64::from(x), 0.0);
        ctx.scale(f64::from(scale_x), 1.0);
        ctx.move_to(f64::from(-logical.x()), f64::from(y));
        unsafe {
            pango_cairo_update_layout(ctx.to_raw_none(), layout.to_glib_none().0);
            pango_cairo_show_layout(ctx.to_raw_none(), layout.to_glib_none().0);
        }
        let _ = ctx.restore();
        surface.flush();
    }

    fn layout_for_context(&self, context: &pango::Context, text: &str) -> Layout {
        let layout = Layout::new(context);
        self.configure_layout(&layout, text);
        layout
    }

    fn configure_layout(&self, layout: &Layout, text: &str) {
        layout.set_font_description(Some(&self.font_description));
        layout.set_text(text);
        layout.set_width(-1);
        layout.set_ellipsize(EllipsizeMode::None);
        layout.set_wrap(WrapMode::WordChar);
        layout.set_single_paragraph_mode(true);
    }
}

fn attrs_for_family(font_family: &FamilyOwned) -> Attrs<'_> {
    Attrs::new().family(font_family.as_family())
}

#[derive(Debug)]
struct ConfigFallback {
    common: Vec<&'static str>,
}

impl ConfigFallback {
    fn new(fonts: impl IntoIterator<Item = impl AsRef<str>>) -> Self {
        let common = fonts
            .into_iter()
            .map(|font| leak_family_name(font.as_ref()))
            .collect();
        Self { common }
    }
}

impl Fallback for ConfigFallback {
    fn common_fallback(&self) -> &[&'static str] {
        &self.common
    }

    fn forbidden_fallback(&self) -> &[&'static str] {
        &[]
    }

    fn script_fallback(&self, _: Script, _: &str) -> &[&'static str] {
        &[]
    }
}

fn parse_font_spec(spec: &str) -> (FamilyOwned, f32) {
    let mut parts = spec.split(':');
    let family = parts.next().unwrap_or("sans-serif").trim();
    let size = parts
        .find_map(|part| {
            part.strip_prefix("size=")
                .or_else(|| part.strip_prefix("pixelsize="))
                .and_then(|value| value.parse::<f32>().ok())
        })
        .unwrap_or(12.0);
    (parse_family(family), size)
}

fn parse_family(name: &str) -> FamilyOwned {
    match name.to_ascii_lowercase().as_str() {
        "sans-serif" | "sans" => FamilyOwned::SansSerif,
        "serif" => FamilyOwned::Serif,
        "cursive" => FamilyOwned::Cursive,
        "fantasy" => FamilyOwned::Fantasy,
        "monospace" | "mono" => FamilyOwned::Monospace,
        _ => FamilyOwned::Name(name.trim().into()),
    }
}

fn leak_family_name(spec: &str) -> &'static str {
    let family = spec.split(':').next().unwrap_or(spec).trim();
    match family.to_ascii_lowercase().as_str() {
        "sans-serif" | "sans" => "sans-serif",
        "serif" => "serif",
        "cursive" => "cursive",
        "fantasy" => "fantasy",
        "monospace" | "mono" => "monospace",
        _ => Box::leak(family.to_string().into_boxed_str()),
    }
}

fn pango_font_description(fonts: &[String]) -> FontDescription {
    let primary = fonts
        .first()
        .map(String::as_str)
        .unwrap_or("sans-serif:size=12");
    let (_, font_size) = parse_font_spec(primary);
    let families = if fonts.is_empty() {
        "sans-serif".to_string()
    } else {
        fonts
            .iter()
            .map(|font| font.split(':').next().unwrap_or(font).trim())
            .filter(|family| !family.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    };

    let mut font_description = FontDescription::new();
    font_description.set_family(&families);
    font_description.set_absolute_size(f64::from(font_size * pango::SCALE as f32));
    font_description
}

fn fill(pixels: &mut [u8], color: Color) {
    for chunk in pixels.chunks_exact_mut(4) {
        chunk.copy_from_slice(&color.to_argb_u32().to_le_bytes());
    }
}

// Clip each segment to the same module-wide rounded shape, so adjacent
// backgrounds meet without adding rounded corners between them.
fn fill_item_rect(
    pixels: &mut [u8],
    (width, height): (u32, u32),
    item: &ItemLayout,
    (x, y, rect_width, rect_height): (i32, i32, i32, i32),
    color: Color,
) {
    let Some(bounds) = item.rounded_background else {
        fill_rect(pixels, width, height, x, y, rect_width, rect_height, color);
        return;
    };
    let radius = bounds
        .radius
        .min(bounds.width as f32 / 2.0)
        .min(item.height as f32 / 2.0);
    if radius <= 0.0 {
        return;
    }

    let top = y.max(item.y).max(0);
    let bottom = (y + rect_height)
        .min(item.y + item.height)
        .min(height as i32);
    for py in top..bottom {
        let edge_distance = (py - item.y).min(item.y + item.height - 1 - py) as f32 + 0.5;
        let inset = if edge_distance < radius {
            let dy = radius - edge_distance;
            (radius - (radius * radius - dy * dy).sqrt() - 0.5)
                .ceil()
                .max(0.0) as i32
        } else {
            0
        };
        let left = x.max(bounds.x + inset);
        let right = (x + rect_width).min(bounds.x + bounds.width - inset);
        if left < right {
            fill_rect(pixels, width, height, left, py, right - left, 1, color);
        }
    }
}

fn fill_rect(
    pixels: &mut [u8],
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    rect_width: i32,
    rect_height: i32,
    color: Color,
) {
    let min_x = x.max(0) as u32;
    let min_y = y.max(0) as u32;
    let max_x = (x + rect_width).clamp(0, width as i32) as u32;
    let max_y = (y + rect_height).clamp(0, height as i32) as u32;
    for py in min_y..max_y {
        for px in min_x..max_x {
            let index = ((py * width + px) * 4) as usize;
            pixels[index..index + 4].copy_from_slice(&color.to_argb_u32().to_le_bytes());
        }
    }
}

fn blend_pixel(pixels: &mut [u8], width: u32, height: u32, x: i32, y: i32, color: TextColor) {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
        return;
    }
    let index = ((y as u32 * width + x as u32) * 4) as usize;
    let alpha = color.a() as f32 / 255.0;
    let inv = 1.0 - alpha;
    pixels[index] = (color.b() as f32 * alpha + pixels[index] as f32 * inv) as u8;
    pixels[index + 1] = (color.g() as f32 * alpha + pixels[index + 1] as f32 * inv) as u8;
    pixels[index + 2] = (color.r() as f32 * alpha + pixels[index + 2] as f32 * inv) as u8;
    pixels[index + 3] = 255;
}

#[link(name = "pangocairo-1.0")]
unsafe extern "C" {
    fn pango_cairo_font_map_get_default() -> *mut pango::ffi::PangoFontMap;
    fn pango_cairo_create_layout(cr: *mut cairo::ffi::cairo_t) -> *mut pango::ffi::PangoLayout;
    fn pango_cairo_update_layout(
        cr: *mut cairo::ffi::cairo_t,
        layout: *mut pango::ffi::PangoLayout,
    );
    fn pango_cairo_show_layout(cr: *mut cairo::ffi::cairo_t, layout: *mut pango::ffi::PangoLayout);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measure_width_uses_configured_font() {
        let config = BarConfig {
            font: vec!["MxPlus IBM VGA 8x16:size=12".to_string()],
            ..BarConfig::default()
        };
        let mut renderer = Renderer::new(&config);
        assert!(renderer.measure_text("abcdef") > renderer.measure_text("a"));
    }

    #[test]
    fn parses_font_spec_family_and_size() {
        let (family, size) = parse_font_spec("DejaVu Sans:size=14");
        assert_eq!(family, FamilyOwned::Name("DejaVu Sans".into()));
        assert_eq!(size, 14.0);
    }

    #[test]
    fn parses_named_font_keyword() {
        let (family, size) = parse_font_spec("monospace:size=11");
        assert_eq!(family, FamilyOwned::Monospace);
        assert_eq!(size, 11.0);
    }

    #[test]
    fn text_backend_defaults_to_pango() {
        let config = BarConfig::default();
        assert!(matches!(
            TextBackendImpl::new(&config),
            TextBackendImpl::Pango(_)
        ));
    }

    #[test]
    fn text_measurement_does_not_add_implicit_padding() {
        assert_eq!(text_horizontal_padding(), 0);
    }

    #[test]
    fn parses_pixelsize_font_spec() {
        let (family, size) = parse_font_spec("JetBrainsMono Nerd Font:pixelsize=13");
        assert_eq!(family, FamilyOwned::Name("JetBrainsMono Nerd Font".into()));
        assert_eq!(size, 13.0);
    }

    #[test]
    fn pango_font_description_uses_fallback_families() {
        let description = pango_font_description(&[
            "JetBrainsMono Nerd Font:pixelsize=13".to_string(),
            "Symbols Nerd Font:pixelsize=13".to_string(),
        ]);
        assert_eq!(
            description.family().as_deref(),
            Some("JetBrainsMono Nerd Font, Symbols Nerd Font")
        );
        assert_eq!(description.size(), 13 * pango::SCALE);
    }

    #[test]
    fn leaks_generic_family_keywords_as_static_names() {
        assert_eq!(leak_family_name("sans-serif:size=12"), "sans-serif");
        assert_eq!(
            leak_family_name("MxPlus IBM VGA 8x16"),
            "MxPlus IBM VGA 8x16"
        );
    }

    #[test]
    fn rounded_module_background_and_underline_keep_outer_corners_clear() {
        use crate::layout::RoundedBackground;

        let base = Color::parse("#000000ff").unwrap();
        let background = Color::parse("#112233ff").unwrap();
        let override_color = Color::parse("#445566ff").unwrap();
        let underline = Color::parse("#aabbccff").unwrap();
        let config = BarConfig {
            background: base,
            ..BarConfig::default()
        };
        let mut renderer = Renderer::new(&config);
        let mut pixels = vec![0u8; 12 * 8 * 4];
        let first = ItemLayout {
            module_id: 0,
            x: 2,
            y: 0,
            width: 4,
            text_width: 0,
            text_offset: 0,
            scale_x: 1.0,
            height: 8,
            text: String::new(),
            foreground: None,
            background: Some(background),
            rounded_background: Some(RoundedBackground {
                x: 2,
                width: 8,
                radius: 10.0,
            }),
            underline: Some(underline),
            alpha: 1.0,
            underline_size: 2,
            underline_inset: 0,
        };
        let second = ItemLayout {
            x: 6,
            background: Some(override_color),
            ..first.clone()
        };
        let layout = BarLayout {
            items: vec![first, second],
        };
        renderer.draw(&mut pixels, 12, 8, &config, &layout);

        let pixel = |x: usize, y: usize| {
            let start = (y * 12 + x) * 4;
            u32::from_le_bytes(pixels[start..start + 4].try_into().unwrap())
        };
        // Oversized radii clamp to half the module width/height.
        assert_eq!(pixel(2, 0), base.to_argb_u32());
        assert_eq!(pixel(9, 0), base.to_argb_u32());
        assert_eq!(pixel(2, 7), base.to_argb_u32());
        assert_eq!(pixel(9, 7), base.to_argb_u32());
        assert_eq!(pixel(5, 0), background.to_argb_u32());
        assert_eq!(pixel(6, 0), override_color.to_argb_u32());
        assert_eq!(pixel(2, 4), background.to_argb_u32());
        assert_eq!(pixel(9, 4), override_color.to_argb_u32());
        assert_eq!(pixel(5, 7), underline.to_argb_u32());
        assert_eq!(pixel(6, 7), underline.to_argb_u32());
    }

    #[test]
    fn hover_overrides_all_segments_of_only_the_selected_module() {
        let base = Color::parse("#282828ff").unwrap();
        let hover_bg = Color::parse("#504945ff").unwrap();
        let hover_line = Color::parse("#fabd2fff").unwrap();
        let config = BarConfig {
            background: base,
            ..BarConfig::default()
        };
        let first = ItemLayout {
            module_id: 1,
            x: 0,
            y: 0,
            width: 4,
            text_width: 0,
            text_offset: 0,
            scale_x: 1.0,
            height: 8,
            text: String::new(),
            foreground: None,
            background: None,
            rounded_background: None,
            underline: None,
            alpha: 1.0,
            underline_size: 2,
            underline_inset: 0,
        };
        let layout = BarLayout {
            items: vec![
                first.clone(),
                ItemLayout {
                    x: 4,
                    ..first.clone()
                },
                ItemLayout {
                    x: 8,
                    module_id: 2,
                    ..first
                },
            ],
        };
        let mut renderer = Renderer::new(&config);
        let mut pixels = vec![0; 12 * 8 * 4];
        let pixel = |p: &[u8], x: usize, y: usize| {
            let start = (y * 12 + x) * 4;
            u32::from_le_bytes(p[start..start + 4].try_into().unwrap())
        };
        renderer.draw_with_hover(
            &mut pixels,
            12,
            8,
            &config,
            &layout,
            Some((
                1,
                HoverStyle {
                    background: Some(hover_bg),
                    underline: Some(hover_line),
                    ..HoverStyle::default()
                },
            )),
        );
        for x in [1, 5] {
            assert_eq!(pixel(&pixels, x, 3), hover_bg.to_argb_u32());
            assert_eq!(pixel(&pixels, x, 7), hover_line.to_argb_u32());
        }
        assert_eq!(pixel(&pixels, 9, 3), base.to_argb_u32());
        renderer.draw(&mut pixels, 12, 8, &config, &layout);
        assert!(pixels
            .chunks_exact(4)
            .all(|p| p == base.to_argb_u32().to_le_bytes()));

        // The same hover setting follows a changed bar palette; an explicit
        // workspace background takes precedence over the bar's background.
        let mut layout = layout;
        layout.items[0].background = Some(hover_line);
        for background in [base, Color::parse("#1e1e2eff").unwrap()] {
            let config = BarConfig {
                background,
                ..config.clone()
            };
            renderer.draw_with_hover(
                &mut pixels,
                12,
                8,
                &config,
                &layout,
                Some((
                    1,
                    HoverStyle {
                        lighten: 12,
                        ..HoverStyle::default()
                    },
                )),
            );
            assert_eq!(pixel(&pixels, 1, 3), hover_line.lighten(12).to_argb_u32());
            assert_eq!(pixel(&pixels, 5, 3), background.lighten(12).to_argb_u32());
            assert_eq!(pixel(&pixels, 9, 3), background.to_argb_u32());
            assert_eq!(pixel(&pixels, 5, 7), background.lighten(12).to_argb_u32());
        }
    }

    #[test]
    fn pango_backend_writes_pixels() {
        let config = BarConfig {
            font: vec!["DejaVu Sans:size=14".to_string()],
            ..BarConfig::default()
        };
        let mut backend = PangoTextBackend::new(&config);
        let layout = backend.layout_for_context(&backend.measure_context, "Hello");
        let (_, logical) = layout.pixel_extents();
        assert!(logical.width() > 0);
        let mut pixels = vec![0u8; 80 * 24 * 4];
        fill(
            &mut pixels,
            Color {
                r: 0,
                g: 0,
                b: 0,
                a: 255,
            },
        );
        backend.draw_text(
            &mut pixels,
            (80, 24),
            (0, 0, 20, 24, 1.0),
            "Hello",
            20,
            Color {
                r: 255,
                g: 255,
                b: 255,
                a: 255,
            },
        );
        assert!(pixels.iter().any(|byte| *byte != 0));
    }
}
