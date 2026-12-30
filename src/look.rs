//! What the crosshair looks like, and drawing it into pixels.
//!
//! Sizes are in logical pixels. Arms and the dot sit on whole pixels so they
//! stay sharp; the circle and the X are smoothed. The outline goes under the
//! shape, and the opacity applies to the finished image, so a see-through
//! crosshair doesn't show its outline through the color.

use serde::{Deserialize, Serialize};
use tiny_skia::{FillRule, LineCap, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    /// Four arms around a gap, the classic one.
    #[default]
    Cross,
    /// The cross without its top arm.
    T,
    /// Four diagonal arms.
    X,
    /// A ring.
    Circle,
    /// Only the center dot.
    Dot,
}

impl Style {
    pub const ALL: [Style; 5] = [Style::Cross, Style::T, Style::X, Style::Circle, Style::Dot];

    pub fn name(self) -> &'static str {
        match self {
            Style::Cross => "cross",
            Style::T => "t",
            Style::X => "x",
            Style::Circle => "circle",
            Style::Dot => "dot",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.name() == text)
    }

    /// The next style, for cycling through them.
    pub fn next(self) -> Self {
        let index = Self::ALL
            .iter()
            .position(|style| *style == self)
            .unwrap_or(0);
        Self::ALL[(index + 1) % Self::ALL.len()]
    }
}

/// The limits of each value, so the actions, the card and a hand-edited
/// state file agree.
pub const SIZE: (i32, i32) = (0, 64);
pub const THICKNESS: (i32, i32) = (1, 10);
pub const GAP: (i32, i32) = (0, 32);
pub const OUTLINE: (i32, i32) = (0, 4);
pub const OPACITY: (i32, i32) = (10, 100);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Look {
    pub style: Style,
    /// An arm's length, or the circle's radius.
    pub size: i32,
    /// How thick the lines are; also the dot's side.
    pub thickness: i32,
    /// The space between the center and the arms.
    pub gap: i32,
    /// A dot in the middle, with the other styles.
    pub dot: bool,
    /// `#rrggbb`.
    pub color: String,
    /// The black border around it, in pixels; 0 for none.
    pub outline: i32,
    /// Percent.
    pub opacity: i32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            style: Style::Cross,
            size: 8,
            thickness: 2,
            gap: 4,
            dot: false,
            color: "#00ff00".to_owned(),
            outline: 1,
            opacity: 100,
        }
    }
}

impl Look {
    /// Brings every value into its range, for a state file edited by hand.
    pub fn clamped(mut self) -> Self {
        self.size = self.size.clamp(SIZE.0, SIZE.1);
        self.thickness = self.thickness.clamp(THICKNESS.0, THICKNESS.1);
        self.gap = self.gap.clamp(GAP.0, GAP.1);
        self.outline = self.outline.clamp(OUTLINE.0, OUTLINE.1);
        self.opacity = self.opacity.clamp(OPACITY.0, OPACITY.1);
        if parse_color(&self.color).is_none() {
            self.color = Look::default().color;
        }
        self
    }

    /// A file name for this look's preview, the same for the same look.
    pub fn preview_name(&self) -> String {
        format!(
            "preview-{}-{}-{}-{}-{}-{}-{}-{}.png",
            self.style.name(),
            self.size,
            self.thickness,
            self.gap,
            if self.dot { "dot" } else { "open" },
            self.color.trim_start_matches('#'),
            self.outline,
            self.opacity
        )
    }

    /// How far the shape reaches from the center pixel, outline and a
    /// pixel of room included.
    fn extent(&self) -> i32 {
        let t = self.thickness;
        let half = t / 2 + 1;
        let shape = match self.style {
            Style::Cross | Style::T => half + self.gap + self.size,
            Style::X => {
                let reach = f64::from(self.gap + self.size) + f64::from(t) / 2.0;
                (reach * std::f64::consts::FRAC_1_SQRT_2 + f64::from(t)).ceil() as i32 + 1
            }
            Style::Circle => self.size + half,
            Style::Dot => half,
        };
        shape.max(half) + self.outline + 1
    }
}

/// `#rrggbb` or `rrggbb`, as red, green and blue.
pub fn parse_color(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// A color as `#rrggbb`.
pub fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// A color's hue from 0 to 1, red at both ends; 0 for a grey.
pub fn hue([r, g, b]: [u8; 3]) -> f64 {
    let [r, g, b] = [r, g, b].map(f64::from);
    let most = r.max(g).max(b);
    let spread = most - r.min(g).min(b);
    if spread == 0.0 {
        return 0.0;
    }
    let sixths = if most == r {
        ((g - b) / spread).rem_euclid(6.0)
    } else if most == g {
        (b - r) / spread + 2.0
    } else {
        (r - g) / spread + 4.0
    };
    sixths / 6.0
}

/// The color of a hue from 0 to 1, at full strength.
pub fn full_color(hue: f64) -> [u8; 3] {
    let sixths = hue.clamp(0.0, 1.0) * 6.0;
    [5.0, 3.0, 1.0].map(|shift| {
        let place = (shift + sixths).rem_euclid(6.0);
        let strength = 1.0 - place.min(4.0 - place).clamp(0.0, 1.0);
        (strength * 255.0).round() as u8
    })
}

/// One logical pixel, in the 120ths of a pixel that scales are given in:
/// 120 is 1x, 180 is 1.5x, 240 is 2x.
pub const SCALE_ONE: u32 = 120;

/// A drawn crosshair: a square `side` logical pixels wide, whose middle
/// pixel is the center, in pixels `scale / 120` times as fine.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    /// Logical pixels, always odd.
    pub side: i32,
    /// In 120ths, see [`SCALE_ONE`].
    pub scale: u32,
    /// The buffer's width and height: `side` times the scale, rounded.
    pub buffer: i32,
    /// `buffer` squared pixels, as the compositor's ARGB8888 takes them:
    /// blue, green, red, alpha, with the alpha premultiplied.
    pub pixels: Vec<u8>,
}

impl Image {
    /// The center pixel's distance from the left and top edges.
    pub fn center(&self) -> i32 {
        self.side / 2
    }
}

/// Draws it at `scale`, in 120ths of a pixel per logical pixel.
pub fn render(look: &Look, scale: u32) -> Image {
    let scale = scale.max(1);
    let (side, pixmap) = draw(look, scale);
    let buffer = pixmap.width() as i32;
    let mut bytes = pixmap.take();
    // RGBA to the compositor's BGRA.
    for pixel in bytes.as_chunks_mut::<4>().0 {
        let [r, g, b, a] = *pixel;
        *pixel = [b, g, r, a];
    }
    Image {
        side,
        scale,
        buffer,
        pixels: bytes,
    }
}

/// The preview's width and height in pixels. The page shows it at half that,
/// so it stays sharp on a screen at twice the scale.
const PREVIEW: i32 = 300;
/// The most one crosshair pixel is enlarged in the preview.
const PREVIEW_ZOOM: i32 = 12;
/// What's behind the crosshair in the preview: a grey, so a black outline
/// and white both show.
const PREVIEW_GREY: [u8; 3] = [0x4a, 0x4a, 0x4f];

/// The crosshair's own pixels enlarged on grey, as a PNG for the control
/// center's page. Each pixel is a whole block, because the page's images are
/// smoothed when they're enlarged there.
pub fn preview(look: &Look) -> Option<Vec<u8>> {
    let (side, pixmap) = draw(look, SCALE_ONE);
    let zoom = preview_zoom(side);
    let corner = (PREVIEW - side * zoom) / 2;
    let mut enlarged = Pixmap::new(PREVIEW as u32, PREVIEW as u32)?;
    let blocks = enlarged.data_mut().as_chunks_mut::<4>().0;
    let source = pixmap.data().as_chunks::<4>().0;
    for (at, block) in (0..).zip(blocks) {
        let x = (at % PREVIEW - corner).div_euclid(zoom);
        let y = (at / PREVIEW - corner).div_euclid(zoom);
        let inside = (0..side).contains(&x) && (0..side).contains(&y);
        let [r, g, b, a] = if inside {
            source[(y * side + x) as usize]
        } else {
            [0; 4]
        };
        // The crosshair is premultiplied: only the grey takes the alpha.
        let over = |color: u8, grey: u8| {
            color.saturating_add((u32::from(grey) * u32::from(255 - a) / 255) as u8)
        };
        let [grey_r, grey_g, grey_b] = PREVIEW_GREY;
        *block = [over(r, grey_r), over(g, grey_g), over(b, grey_b), 255];
    }
    enlarged.encode_png().ok()
}

/// How many times a crosshair `side` pixels wide is enlarged: an even
/// number, so its blocks are whole pixels at the preview's half size too,
/// but 1 for the few that only fit as they are.
fn preview_zoom(side: i32) -> i32 {
    match PREVIEW / side.max(1) {
        0 | 1 => 1,
        zoom => (zoom / 2 * 2).min(PREVIEW_ZOOM),
    }
}

/// A round swatch of `color` as a PNG, for the page: a view only has the
/// theme's own colors.
pub fn swatch([r, g, b]: [u8; 3]) -> Option<Vec<u8>> {
    // Twice the 28 pixels the page shows it at, or more.
    let side = 64;
    let mut pixmap = Pixmap::new(side, side)?;
    let middle = side as f32 / 2.0;
    let mut circle = PathBuilder::new();
    circle.push_circle(middle, middle, middle);
    let mut paint = Paint::default();
    paint.set_color_rgba8(r, g, b, 255);
    paint.anti_alias = true;
    pixmap.fill_path(
        &circle.finish()?,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    pixmap.encode_png().ok()
}

/// Draws it, with the opacity applied, in premultiplied RGBA.
fn draw(look: &Look, scale: u32) -> (i32, Pixmap) {
    let e = look.extent();
    let side = 2 * e + 1;
    let s = scale as f32 / SCALE_ONE as f32;
    let pixels = ((side as f32 * s).round() as i32).max(1);
    let mut pixmap = Pixmap::new(pixels as u32, pixels as u32).expect("a crosshair fits in memory");

    let [r, g, b] = parse_color(&look.color).unwrap_or([0, 255, 0]);
    let mut fill = Paint::default();
    fill.set_color_rgba8(r, g, b, 255);
    let mut outline = Paint::default();
    outline.set_color_rgba8(0, 0, 0, 255);

    let t = look.thickness;
    let o = look.outline;
    // The lines' band around the center pixel: [lo, hi) on both axes.
    let lo = e - (t - 1) / 2;
    let hi = lo + t;
    let center = (lo + hi) as f32 / 2.0 * s;

    // Rectangles on whole logical pixels: arms and the dot.
    let mut rects: Vec<(i32, i32, i32, i32)> = Vec::new();
    let (gap, size) = (look.gap, look.size);
    if matches!(look.style, Style::Cross | Style::T) && size > 0 {
        rects.push((hi + gap, lo, hi + gap + size, hi)); // right
        rects.push((lo - gap - size, lo, lo - gap, hi)); // left
        rects.push((lo, hi + gap, hi, hi + gap + size)); // bottom
        if look.style == Style::Cross {
            rects.push((lo, lo - gap - size, hi, lo - gap)); // top
        }
    }
    if look.dot || look.style == Style::Dot {
        rects.push((lo, lo, hi, hi));
    }
    // Edges on whole buffer pixels, so the arms stay sharp at any scale.
    let edge = |at: i32| (at as f32 * s).round();
    let rect = |(x0, y0, x1, y1): (i32, i32, i32, i32), grow: i32| {
        Rect::from_ltrb(
            edge(x0 - grow),
            edge(y0 - grow),
            edge(x1 + grow),
            edge(y1 + grow),
        )
    };

    // Smoothed strokes: the ring and the diagonal arms.
    let mut strokes = PathBuilder::new();
    let mut stroked = false;
    match look.style {
        Style::Circle if size > 0 => {
            strokes.push_circle(center, center, size as f32 * s);
            stroked = true;
        }
        Style::X if size > 0 => {
            let near = (gap as f32 + t as f32 / 2.0) * s;
            let far = near + size as f32 * s;
            let d = std::f32::consts::FRAC_1_SQRT_2;
            for (dx, dy) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                strokes.move_to(center + dx * near * d, center + dy * near * d);
                strokes.line_to(center + dx * far * d, center + dy * far * d);
            }
            stroked = true;
        }
        _ => {}
    }
    let strokes = if stroked { strokes.finish() } else { None };
    let line = |width: i32, cap: LineCap| Stroke {
        width: width as f32 * s,
        line_cap: cap,
        ..Stroke::default()
    };

    // The outline first, all of it, so it never covers the color.
    if o > 0 {
        outline.anti_alias = false;
        for r in &rects {
            if let Some(r) = rect(*r, o) {
                pixmap.fill_rect(r, &outline, Transform::identity(), None);
            }
        }
        if let Some(path) = &strokes {
            outline.anti_alias = true;
            // A square cap lengthens the diagonal arms by the outline.
            let cap = if look.style == Style::X {
                LineCap::Square
            } else {
                LineCap::Butt
            };
            pixmap.stroke_path(
                path,
                &outline,
                &line(t + 2 * o, cap),
                Transform::identity(),
                None,
            );
        }
    }
    fill.anti_alias = false;
    for r in &rects {
        if let Some(r) = rect(*r, 0) {
            pixmap.fill_rect(r, &fill, Transform::identity(), None);
        }
    }
    if let Some(path) = &strokes {
        fill.anti_alias = true;
        pixmap.stroke_path(
            path,
            &fill,
            &line(t, LineCap::Butt),
            Transform::identity(),
            None,
        );
    }

    // Opacity on the finished image.
    let opacity = look.opacity.clamp(OPACITY.0, OPACITY.1) as u32;
    if opacity < 100 {
        for pixel in pixmap.data_mut().as_chunks_mut::<4>().0 {
            *pixel = pixel.map(|channel| ((u32::from(channel) * opacity + 50) / 100) as u8);
        }
    }
    (side, pixmap)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The pixel at logical (x, y) from the center, as [b, g, r, a]: the
    /// buffer pixel under that logical pixel's middle.
    fn at(image: &Image, x: i32, y: i32) -> [u8; 4] {
        let s = image.scale as f32 / SCALE_ONE as f32;
        let px = (((image.center() + x) as f32 + 0.5) * s) as i32;
        let py = (((image.center() + y) as f32 + 0.5) * s) as i32;
        let i = ((py * image.buffer + px) * 4) as usize;
        [
            image.pixels[i],
            image.pixels[i + 1],
            image.pixels[i + 2],
            image.pixels[i + 3],
        ]
    }

    const GREEN: [u8; 4] = [0, 255, 0, 255];
    const BLACK: [u8; 4] = [0, 0, 0, 255];
    const CLEAR: [u8; 4] = [0, 0, 0, 0];

    #[test]
    fn the_default_cross_has_a_gap_and_four_arms() {
        let look = Look {
            thickness: 1,
            ..Look::default()
        };
        let image = render(&look, 120);
        assert_eq!(image.side % 2, 1);
        assert_eq!(at(&image, 0, 0), CLEAR);
        // The gap is 4 and the arms start right after it.
        assert_eq!(at(&image, 4, 0), BLACK);
        assert_eq!(at(&image, 5, 0), GREEN);
        assert_eq!(at(&image, 12, 0), GREEN);
        assert_eq!(at(&image, 13, 0), BLACK);
        assert_eq!(at(&image, -5, 0), GREEN);
        assert_eq!(at(&image, 0, -5), GREEN);
        assert_eq!(at(&image, 0, 5), GREEN);
    }

    #[test]
    fn a_t_has_no_top_arm() {
        let look = Look {
            style: Style::T,
            thickness: 1,
            outline: 0,
            ..Look::default()
        };
        let image = render(&look, 120);
        assert_eq!(at(&image, 0, -5), CLEAR);
        assert_eq!(at(&image, 0, 5), GREEN);
    }

    #[test]
    fn the_dot_sits_on_the_center_pixel() {
        let look = Look {
            style: Style::Dot,
            thickness: 1,
            outline: 0,
            color: "#ff0000".to_owned(),
            ..Look::default()
        };
        let image = render(&look, 120);
        assert_eq!(at(&image, 0, 0), [0, 0, 255, 255]);
        assert_eq!(at(&image, 1, 0), CLEAR);
        let dotted = render(
            &Look {
                dot: true,
                ..Look::default()
            },
            120,
        );
        assert_eq!(at(&dotted, 0, 0), GREEN);
    }

    #[test]
    fn opacity_fades_the_outline_with_the_color() {
        let look = Look {
            thickness: 1,
            opacity: 50,
            ..Look::default()
        };
        let image = render(&look, 120);
        assert_eq!(at(&image, 5, 0), [0, 128, 0, 128]);
        assert_eq!(at(&image, 4, 0), [0, 0, 0, 128]);
    }

    #[test]
    fn a_ring_is_round_and_hollow() {
        let look = Look {
            style: Style::Circle,
            size: 10,
            outline: 0,
            ..Look::default()
        };
        let image = render(&look, 120);
        assert_eq!(at(&image, 0, 0)[3], 0);
        assert!(at(&image, 10, 0)[3] > 200);
        assert!(at(&image, 0, -10)[3] > 200);
        assert_eq!(at(&image, 4, 4)[3], 0);
    }

    #[test]
    fn scale_makes_every_pixel_finer() {
        let one = render(&Look::default(), 120);
        let two = render(&Look::default(), 240);
        assert_eq!(one.side, two.side);
        assert_eq!(two.pixels.len(), one.pixels.len() * 4);
        assert_eq!(at(&two, 6, 0), GREEN);
    }

    #[test]
    fn a_fractional_scale_rounds_the_buffer_and_keeps_the_shape() {
        let look = Look {
            thickness: 1,
            ..Look::default()
        };
        let one = render(&look, 120);
        let half = render(&look, 180);
        assert_eq!(one.side, half.side);
        assert_eq!(half.buffer, (half.side as f32 * 1.5).round() as i32);
        assert_eq!(half.pixels.len(), (half.buffer * half.buffer * 4) as usize);
        assert_eq!(at(&half, 0, 0), CLEAR);
        assert_eq!(at(&half, 6, 0), GREEN);
        assert_eq!(at(&half, 0, -6), GREEN);
        // Every pixel is either fully in or fully out of an arm: no blur.
        let row = (half.center() as f32 * 1.5) as i32;
        for x in 0..half.buffer {
            let alpha = half.pixels[((row * half.buffer + x) * 4 + 3) as usize];
            assert!(alpha == 0 || alpha == 255, "pixel {x} has alpha {alpha}");
        }
    }

    /// The preview's pixel at (x, y) from its corner, as [r, g, b, a].
    fn preview_at(pixmap: &Pixmap, x: i32, y: i32) -> [u8; 4] {
        pixmap.data().as_chunks::<4>().0[(y * PREVIEW + x) as usize]
    }

    #[test]
    fn the_preview_enlarges_each_pixel_into_a_block_on_grey() {
        let look = Look {
            thickness: 1,
            ..Look::default()
        };
        let png = preview(&look).unwrap();
        let pixmap = Pixmap::decode_png(&png).unwrap();
        assert_eq!((pixmap.width(), pixmap.height()), (300, 300));
        let image = render(&look, SCALE_ONE);
        let zoom = preview_zoom(image.side);
        assert_eq!(zoom % 2, 0);
        let corner = (PREVIEW - image.side * zoom) / 2;
        let block = |x: i32| corner + (image.center() + x) * zoom;
        let grey = [0x4a, 0x4a, 0x4f, 255];
        for within in 0..zoom {
            let row = block(0) + within;
            // The gap, the outline, the arm, its end and the room after it.
            assert_eq!(preview_at(&pixmap, block(0) + within, row), grey);
            assert_eq!(preview_at(&pixmap, block(4) + within, row), [0, 0, 0, 255]);
            assert_eq!(
                preview_at(&pixmap, block(5) + within, row),
                [0, 255, 0, 255]
            );
            assert_eq!(
                preview_at(&pixmap, block(12) + within, row),
                [0, 255, 0, 255]
            );
            assert_eq!(preview_at(&pixmap, block(13) + within, row), [0, 0, 0, 255]);
            assert_eq!(preview_at(&pixmap, block(14) + within, row), grey);
        }
        assert_eq!(preview_at(&pixmap, 0, 0), grey);
        assert_eq!(preview_at(&pixmap, 299, 299), grey);
    }

    #[test]
    fn a_see_through_preview_blends_with_the_grey() {
        let look = Look {
            style: Style::Dot,
            color: "#ffffff".to_owned(),
            opacity: 50,
            ..Look::default()
        };
        let pixmap = Pixmap::decode_png(&preview(&look).unwrap()).unwrap();
        let [r, g, b, a] = preview_at(&pixmap, 150, 150);
        assert_eq!((r, g, b, a), (164, 164, 167, 255));
    }

    #[test]
    fn the_largest_crosshair_fits_the_preview() {
        for style in Style::ALL {
            let look = Look {
                style,
                size: SIZE.1,
                thickness: THICKNESS.1,
                gap: GAP.1,
                outline: OUTLINE.1,
                ..Look::default()
            };
            let side = render(&look, SCALE_ONE).side;
            assert!(side * preview_zoom(side) <= PREVIEW, "{style:?}: {side}");
        }
    }

    #[test]
    fn looks_that_differ_have_previews_of_their_own() {
        let look = Look::default();
        assert_eq!(
            look.preview_name(),
            "preview-cross-8-2-4-open-00ff00-1-100.png"
        );
        let dotted = Look {
            dot: true,
            ..Look::default()
        };
        assert_ne!(look.preview_name(), dotted.preview_name());
    }

    #[test]
    fn a_swatch_is_round() {
        let pixmap = Pixmap::decode_png(&swatch([255, 128, 0]).unwrap()).unwrap();
        let at = |x: usize, y: usize| pixmap.data().as_chunks::<4>().0[y * 64 + x];
        assert_eq!(at(32, 32), [255, 128, 0, 255]);
        assert_eq!(at(0, 0), [0, 0, 0, 0]);
    }

    #[test]
    fn hues_and_colors_go_both_ways() {
        assert_eq!(full_color(0.0), [255, 0, 0]);
        assert_eq!(full_color(1.0 / 3.0), [0, 255, 0]);
        assert_eq!(full_color(0.5), [0, 255, 255]);
        assert_eq!(full_color(2.0 / 3.0), [0, 0, 255]);
        assert_eq!(full_color(7.0), [255, 0, 0]);
        assert_eq!(hue([255, 255, 255]), 0.0);
        assert_eq!(hue([0, 0, 0]), 0.0);
        assert!((hue([255, 0, 255]) - 5.0 / 6.0).abs() < 1e-9);
        for step in 0..360 {
            let at = f64::from(step) / 360.0;
            assert!((hue(full_color(at)) - at).abs() < 0.001, "{at}");
        }
    }

    #[test]
    fn styles_and_colors_parse() {
        assert_eq!(Style::parse("circle"), Some(Style::Circle));
        assert_eq!(Style::parse("star"), None);
        assert_eq!(Style::Dot.next(), Style::Cross);
        assert_eq!(parse_color("#FF8000"), Some([255, 128, 0]));
        assert_eq!(parse_color("ff8000"), Some([255, 128, 0]));
        assert_eq!(parse_color("#ff80"), None);
        let wild = Look {
            size: 500,
            color: "blue".to_owned(),
            ..Look::default()
        }
        .clamped();
        assert_eq!((wild.size, wild.color.as_str()), (64, "#00ff00"));
    }
}
