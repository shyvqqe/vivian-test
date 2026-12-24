use crate::models::MemberRecord;
use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
use std::sync::OnceLock;
use std::time::Duration;

const CARD_W: u32 = 960;
const CARD_H: u32 = 380;

static FONT_BYTES: OnceLock<Option<(Vec<u8>, Vec<u8>)>> = OnceLock::new();

#[derive(Clone, Copy)]
struct AvatarPalette {
    primary: [u8; 3],
    secondary: [u8; 3],
    highlight: [u8; 3],
    dark: [u8; 3],
}

fn load_font_pair() -> Option<(&'static [u8], &'static [u8])> {
    let pair = FONT_BYTES.get_or_init(|| {
        let regular_candidates = [
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        ];
        let bold_candidates = [
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
        ];

        let regular = regular_candidates
            .iter()
            .find_map(|p| std::fs::read(p).ok())?;
        let bold = bold_candidates
            .iter()
            .find_map(|p| std::fs::read(p).ok())
            .unwrap_or_else(|| regular.clone());
        Some((regular, bold))
    });
    pair.as_ref().map(|(r, b)| (r.as_slice(), b.as_slice()))
}

fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    [
        (f32::from(a[0]) * (1.0 - t) + f32::from(b[0]) * t).round().clamp(0.0, 255.0) as u8,
        (f32::from(a[1]) * (1.0 - t) + f32::from(b[1]) * t).round().clamp(0.0, 255.0) as u8,
        (f32::from(a[2]) * (1.0 - t) + f32::from(b[2]) * t).round().clamp(0.0, 255.0) as u8,
    ]
}

fn extract_avatar_palette(avatar: Option<&RgbaImage>, seed: &str) -> AvatarPalette {
    if let Some(src) = avatar {
        let thumb = image::imageops::resize(src, 24, 24, FilterType::Triangle);
        let mut sum_r = 0.0_f32;
        let mut sum_g = 0.0_f32;
        let mut sum_b = 0.0_f32;
        let mut total_w = 0.0_f32;
        let mut best_vibrant = [165_u8, 132, 124];
        let mut best_score = -1.0_f32;
        let mut brightest = [220_u8, 198, 186];
        let mut brightest_lum = -1.0_f32;

        for px in thumb.pixels() {
            if px[3] < 40 {
                continue;
            }
            let r = f32::from(px[0]);
            let g = f32::from(px[1]);
            let b = f32::from(px[2]);
            let maxc = r.max(g).max(b);
            let minc = r.min(g).min(b);
            let sat = if maxc > 0.0 { (maxc - minc) / maxc } else { 0.0 };
            let lum = (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
            let weight = 0.4 + sat * 1.6;
            sum_r += r * weight;
            sum_g += g * weight;
            sum_b += b * weight;
            total_w += weight;

            let v_score = (sat * 1.7 + 0.25) * (1.0 - (lum - 0.52).abs());
            if v_score > best_score {
                best_score = v_score;
                best_vibrant = [px[0], px[1], px[2]];
            }
            if lum > brightest_lum && lum < 0.94 {
                brightest_lum = lum;
                brightest = [px[0], px[1], px[2]];
            }
        }

        if total_w > 0.0 {
            let avg = [
                (sum_r / total_w).round().clamp(0.0, 255.0) as u8,
                (sum_g / total_w).round().clamp(0.0, 255.0) as u8,
                (sum_b / total_w).round().clamp(0.0, 255.0) as u8,
            ];
            return AvatarPalette {
                primary: avg,
                secondary: best_vibrant,
                highlight: brightest,
                dark: mix_rgb(avg, [18, 14, 20], 0.62),
            };
        }
    }

    let hash: usize = seed.bytes().fold(0_usize, |acc, b| acc.wrapping_mul(31).wrapping_add(usize::from(b)));
    let fallback = match hash % 3 {
        0 => ([122, 96, 88], [168, 128, 114], [218, 188, 174]),
        1 => ([104, 84, 128], [156, 122, 186], [210, 186, 232]),
        _ => ([74, 106, 122], [116, 162, 180], [182, 222, 234]),
    };
    AvatarPalette {
        primary: fallback.0,
        secondary: fallback.1,
        highlight: fallback.2,
        dark: mix_rgb(fallback.0, [18, 14, 20], 0.62),
    }
}

fn blend_pixel(img: &mut RgbaImage, x: i32, y: i32, src: Rgba<u8>) {
    if x < 0 || y < 0 {
        return;
    }
    let ux = x as u32;
    let uy = y as u32;
    if ux >= img.width() || uy >= img.height() || src[3] == 0 {
        return;
    }
    let dst = img.get_pixel_mut(ux, uy);
    let sa = f32::from(src[3]) / 255.0;
    let da = f32::from(dst[3]) / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.0 {
        return;
    }
    for i in 0..3 {
        let sc = f32::from(src[i]);
        let dc = f32::from(dst[i]);
        dst[i] = ((sc * sa + dc * da * (1.0 - sa)) / out_a).round().clamp(0.0, 255.0) as u8;
    }
    dst[3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
}

fn create_adaptive_canvas(palette: AvatarPalette) -> RgbaImage {
    let mut img = RgbaImage::new(CARD_W, CARD_H);
    let top_col = mix_rgb(palette.secondary, [36, 28, 32], 0.25);
    let mid_col = palette.primary;
    let bot_col = palette.dark;

    for y in 0..CARD_H {
        let ty = y as f32 / (CARD_H - 1) as f32;
        for x in 0..CARD_W {
            let tx = x as f32 / (CARD_W - 1) as f32;
            let t = (0.55 * tx + 0.45 * ty).clamp(0.0, 1.0);
            let col = if t < 0.5 {
                mix_rgb(top_col, mid_col, t * 2.0)
            } else {
                mix_rgb(mid_col, bot_col, (t - 0.5) * 2.0)
            };
            img.put_pixel(x, y, Rgba([col[0], col[1], col[2], 255]));
        }
    }

    draw_glow(
        &mut img,
        180.0,
        75.0,
        280.0,
        Rgba([palette.highlight[0], palette.highlight[1], palette.highlight[2], 95]),
    );
    draw_glow(
        &mut img,
        800.0,
        290.0,
        310.0,
        Rgba([palette.secondary[0], palette.secondary[1], palette.secondary[2], 78]),
    );

    // Frosted translucent glass card shell
    let glass_col = mix_rgb(palette.primary, [28, 22, 26], 0.35);
    fill_rounded_rect(
        &mut img,
        42,
        32,
        CARD_W - 84,
        CARD_H - 64,
        28.0,
        Rgba([glass_col[0], glass_col[1], glass_col[2], 145]),
    );
    stroke_rounded_rect(
        &mut img,
        42,
        32,
        CARD_W - 84,
        CARD_H - 64,
        28.0,
        Rgba([255, 255, 255, 92]),
    );
    img
}

fn create_base_canvas() -> RgbaImage {
    let mut img = RgbaImage::new(900, 320);
    for y in 0..320 {
        let ty = y as f32 / 319.0;
        for x in 0..900 {
            let tx = x as f32 / 899.0;
            let diag = 0.55 * tx + 0.45 * ty;
            let r = (18.0 + diag * 16.0) as u8;
            let g = (15.0 + diag * 11.0) as u8;
            let b = (28.0 + diag * 22.0) as u8;
            img.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }
    draw_glow(&mut img, 760.0, 62.0, 260.0, Rgba([154, 124, 232, 46]));
    draw_glow(&mut img, 150.0, 265.0, 220.0, Rgba([191, 176, 208, 34]));
    fill_rounded_rect(&mut img, 24, 24, 852, 272, 22.0, Rgba([26, 22, 38, 205]));
    stroke_rounded_rect(&mut img, 24, 24, 852, 272, 22.0, Rgba([191, 176, 208, 42]));
    img
}

fn draw_glow(img: &mut RgbaImage, cx: f32, cy: f32, radius: f32, color: Rgba<u8>) {
    let min_x = ((cx - radius).floor() as i32).max(0);
    let max_x = ((cx + radius).ceil() as i32).min(img.width() as i32 - 1);
    let min_y = ((cy - radius).floor() as i32).max(0);
    let max_y = ((cy + radius).ceil() as i32).min(img.height() as i32 - 1);
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let dx = x as f32 - cx;
            let dy = y as f32 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist < radius {
                let t = 1.0 - dist / radius;
                let falloff = t * t;
                let alpha = (f32::from(color[3]) * falloff).round().clamp(0.0, 255.0) as u8;
                if alpha > 0 {
                    blend_pixel(img, x, y, Rgba([color[0], color[1], color[2], alpha]));
                }
            }
        }
    }
}

fn rounded_rect_sdf(px: f32, py: f32, rx: f32, ry: f32, rw: f32, rh: f32, r: f32) -> f32 {
    let cx = rx + rw * 0.5;
    let cy = ry + rh * 0.5;
    let hx = rw * 0.5 - r;
    let hy = rh * 0.5 - r;
    let qx = (px - cx).abs() - hx;
    let qy = (py - cy).abs() - hy;
    let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let inside = qx.max(qy).min(0.0);
    out + inside - r
}

fn fill_rounded_rect(
    img: &mut RgbaImage,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    radius: f32,
    color: Rgba<u8>,
) {
    let x0 = (x as i32 - 1).max(0);
    let y0 = (y as i32 - 1).max(0);
    let x1 = ((x + w) as i32 + 1).min(img.width() as i32 - 1);
    let y1 = ((y + h) as i32 + 1).min(img.height() as i32 - 1);
    for py in y0..=y1 {
        for px in x0..=x1 {
            let d = rounded_rect_sdf(
                px as f32 + 0.5,
                py as f32 + 0.5,
                x as f32,
                y as f32,
                w as f32,
                h as f32,
                radius,
            );
            if d < 0.75 {
                let cov = (0.75 - d).clamp(0.0, 1.0);
                let a = (f32::from(color[3]) * cov).round() as u8;
                blend_pixel(img, px, py, Rgba([color[0], color[1], color[2], a]));
            }
        }
    }
}

fn stroke_rounded_rect(
    img: &mut RgbaImage,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    radius: f32,
    color: Rgba<u8>,
) {
    let x0 = (x as i32 - 1).max(0);
    let y0 = (y as i32 - 1).max(0);
    let x1 = ((x + w) as i32 + 1).min(img.width() as i32 - 1);
    let y1 = ((y + h) as i32 + 1).min(img.height() as i32 - 1);
    for py in y0..=y1 {
        for px in x0..=x1 {
            let d = rounded_rect_sdf(
                px as f32 + 0.5,
                py as f32 + 0.5,
                x as f32,
                y as f32,
                w as f32,
                h as f32,
                radius,
            );
            let ring = 1.2 - d.abs();
            if ring > 0.0 {
                let cov = ring.clamp(0.0, 1.0);
                let a = (f32::from(color[3]) * cov).round() as u8;
                blend_pixel(img, px, py, Rgba([color[0], color[1], color[2], a]));
            }
        }
    }
}

fn text_width(font: &FontRef<'_>, scale_px: f32, text: &str) -> f32 {
    let scale = PxScale::from(scale_px);
    let scaled = font.as_scaled(scale);
    let mut width = 0.0_f32;
    let mut prev = None;
    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            width += scaled.kern(p, gid);
        }
        width += scaled.h_advance(gid);
        prev = Some(gid);
    }
    width
}

fn fit_text(font: &FontRef<'_>, scale_px: f32, text: &str, max_width: f32) -> String {
    let trimmed = text.trim();
    if text_width(font, scale_px, trimmed) <= max_width {
        return trimmed.to_string();
    }
    let mut chars: Vec<char> = trimmed.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let candidate: String = chars.iter().collect::<String>() + "...";
        if text_width(font, scale_px, &candidate) <= max_width {
            return candidate;
        }
    }
    String::new()
}

fn draw_text(
    img: &mut RgbaImage,
    font: &FontRef<'_>,
    scale_px: f32,
    x: f32,
    baseline_y: f32,
    color: Rgba<u8>,
    text: &str,
) {
    let scale = PxScale::from(scale_px);
    let scaled = font.as_scaled(scale);
    let mut cursor_x = x;
    let mut prev = None;

    for ch in text.chars() {
        let gid = scaled.glyph_id(ch);
        if let Some(p) = prev {
            cursor_x += scaled.kern(p, gid);
        }
        let glyph = gid.with_scale_and_position(scale, point(cursor_x, baseline_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                if cov > 0.01 {
                    let px = bounds.min.x as i32 + gx as i32;
                    let py = bounds.min.y as i32 + gy as i32;
                    let a = (cov * f32::from(color[3])).round().clamp(0.0, 255.0) as u8;
                    blend_pixel(img, px, py, Rgba([color[0], color[1], color[2], a]));
                }
            });
        }
        cursor_x += scaled.h_advance(gid);
        prev = Some(gid);
    }
}

async fn fetch_avatar(http: &reqwest::Client, url: Option<&str>) -> Option<RgbaImage> {
    let raw = url?.trim();
    if raw.is_empty() {
        return None;
    }
    let normalized = if raw.contains(".webp") {
        raw.replace(".webp", ".png")
    } else {
        raw.to_string()
    };
    let resp = http
        .get(&normalized)
        .timeout(Duration::from_millis(2500))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    let decoded = image::load_from_memory(&bytes).ok()?;
    Some(decoded.to_rgba8())
}

fn draw_avatar_circle(
    img: &mut RgbaImage,
    avatar: Option<&RgbaImage>,
    cx: f32,
    cy: f32,
    radius: f32,
    ring_color: [u8; 3],
    fallback_char: char,
    bold_font: &FontRef<'_>,
) {
    let outer_r = radius + 4.5;
    let x0 = ((cx - outer_r - 2.0).floor() as i32).max(0);
    let y0 = ((cy - outer_r - 2.0).floor() as i32).max(0);
    let x1 = ((cx + outer_r + 2.0).ceil() as i32).min(img.width() as i32 - 1);
    let y1 = ((cy + outer_r + 2.0).ceil() as i32).min(img.height() as i32 - 1);

    for py in y0..=y1 {
        for px in x0..=x1 {
            let dx = px as f32 + 0.5 - cx;
            let dy = py as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist <= outer_r && dist >= radius - 0.5 {
                let ring_cov = ((outer_r - dist).min(dist - (radius - 1.5))).clamp(0.0, 1.0);
                let a = (230.0 * ring_cov).round() as u8;
                blend_pixel(img, px, py, Rgba([ring_color[0], ring_color[1], ring_color[2], a]));
            }
        }
    }

    if let Some(src) = avatar {
        let size = (radius * 2.0).round() as u32;
        let resized = image::imageops::resize(src, size, size, FilterType::Lanczos3);
        let top_x = (cx - radius).round() as i32;
        let top_y = (cy - radius).round() as i32;
        for py in 0..size {
            for px in 0..size {
                let gx = top_x + px as i32;
                let gy = top_y + py as i32;
                let dx = gx as f32 + 0.5 - cx;
                let dy = gy as f32 + 0.5 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist < radius + 0.6 {
                    let cov = (radius + 0.6 - dist).clamp(0.0, 1.0);
                    let mut p = *resized.get_pixel(px, py);
                    p[3] = (f32::from(p[3]) * cov).round() as u8;
                    blend_pixel(img, gx, gy, p);
                }
            }
        }
    } else {
        for py in y0..=y1 {
            for px in x0..=x1 {
                let dx = px as f32 + 0.5 - cx;
                let dy = py as f32 + 0.5 - cy;
                let dist = (dx * dx + dy * dy).sqrt();
                if dist < radius + 0.6 {
                    let cov = (radius + 0.6 - dist).clamp(0.0, 1.0);
                    let a = (255.0 * cov).round() as u8;
                    blend_pixel(img, px, py, Rgba([58, 48, 66, a]));
                }
            }
        }
        let letter = fallback_char.to_uppercase().to_string();
        let lw = text_width(bold_font, 64.0, &letter);
        draw_text(
            img,
            bold_font,
            64.0,
            cx - lw * 0.5,
            cy + 22.0,
            Rgba([244, 240, 255, 255]),
            &letter,
        );
    }
}

fn draw_play_button(img: &mut RgbaImage, cx: f32, cy: f32, r: f32) {
    let x0 = ((cx - r - 2.0).floor() as i32).max(0);
    let y0 = ((cy - r - 2.0).floor() as i32).max(0);
    let x1 = ((cx + r + 2.0).ceil() as i32).min(img.width() as i32 - 1);
    let y1 = ((cy + r + 2.0).ceil() as i32).min(img.height() as i32 - 1);
    for py in y0..=y1 {
        for px in x0..=x1 {
            let dx = px as f32 + 0.5 - cx;
            let dy = py as f32 + 0.5 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if d <= r {
                blend_pixel(img, px, py, Rgba([255, 255, 255, 52]));
                if d >= r - 1.4 {
                    blend_pixel(img, px, py, Rgba([255, 255, 255, 95]));
                }
            }
            // Play triangle inside circle
            let tx = dx + 3.0;
            if tx >= -2.0 && tx <= 10.0 && dy.abs() <= (10.0 - tx) * 0.62 {
                blend_pixel(img, px, py, Rgba([248, 245, 242, 235]));
            }
        }
    }
}

fn encode_png(img: RgbaImage) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    DynamicImage::ImageRgba8(img)
        .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
        .ok()?;
    Some(buf)
}

pub async fn render_welcome_card(
    http: &reqwest::Client,
    username: &str,
    guild_name: &str,
    member_number: u64,
    avatar_url: Option<&str>,
) -> Option<Vec<u8>> {
    let (reg_bytes, bold_bytes) = load_font_pair()?;
    let reg_font = FontRef::try_from_slice(reg_bytes).ok()?;
    let bold_font = FontRef::try_from_slice(bold_bytes).ok()?;
    let avatar = fetch_avatar(http, avatar_url).await;

    let mut img = create_base_canvas();
    let initial = username.chars().next().unwrap_or('V');
    draw_avatar_circle(
        &mut img,
        avatar.as_ref(),
        144.0,
        160.0,
        74.0,
        [226, 214, 242],
        initial,
        &bold_font,
    );

    fill_rounded_rect(&mut img, 252, 64, 232, 32, 16.0, Rgba([154, 124, 232, 55]));
    draw_text(
        &mut img,
        &bold_font,
        16.0,
        270.0,
        86.0,
        Rgba([218, 205, 246, 255]),
        "ДОБРО ПОЖАЛОВАТЬ",
    );

    let safe_user = fit_text(&bold_font, 42.0, username, 580.0);
    draw_text(
        &mut img,
        &bold_font,
        42.0,
        252.0,
        146.0,
        Rgba([250, 248, 255, 255]),
        &safe_user,
    );

    let server_line = fit_text(
        &reg_font,
        24.0,
        &format!("на сервер {guild_name}"),
        580.0,
    );
    draw_text(
        &mut img,
        &reg_font,
        24.0,
        252.0,
        186.0,
        Rgba([196, 186, 220, 255]),
        &server_line,
    );

    fill_rounded_rect(&mut img, 252, 218, 210, 42, 12.0, Rgba([44, 38, 64, 220]));
    draw_text(
        &mut img,
        &bold_font,
        19.0,
        272.0,
        246.0,
        Rgba([226, 214, 250, 255]),
        &format!("Участник #{member_number}"),
    );

    fill_rounded_rect(&mut img, 476, 218, 360, 42, 12.0, Rgba([38, 33, 55, 200]));
    draw_text(
        &mut img,
        &reg_font,
        18.0,
        494.0,
        245.0,
        Rgba([176, 166, 202, 255]),
        "Команды: /help · /card · /game",
    );

    encode_png(img)
}

pub async fn render_profile_card(
    http: &reqwest::Client,
    record: &MemberRecord,
    guild_name: &str,
    currency_name: &str,
    rank_pos: Option<usize>,
    avatar_url: Option<&str>,
) -> Option<Vec<u8>> {
    let (reg_bytes, bold_bytes) = load_font_pair()?;
    let reg_font = FontRef::try_from_slice(reg_bytes).ok()?;
    let bold_font = FontRef::try_from_slice(bold_bytes).ok()?;
    let avatar = fetch_avatar(http, avatar_url).await;
    let palette = extract_avatar_palette(avatar.as_ref(), &record.id);

    let mut img = create_adaptive_canvas(palette);
    let initial = record.display_name.chars().next().unwrap_or('V');
    let ring = mix_rgb(palette.highlight, [248, 245, 242], 0.55);
    draw_avatar_circle(&mut img, avatar.as_ref(), 184.0, 158.0, 82.0, ring, initial, &bold_font);

    // Below-avatar frosted Play circle + pinned track line
    draw_play_button(&mut img, 108.0, 286.0, 21.0);
    let track_label = record
        .pinned_track
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("huzzy b — любовь / война");
    let safe_track = fit_text(&reg_font, 16.0, track_label, 195.0);
    draw_text(
        &mut img,
        &reg_font,
        16.0,
        140.0,
        292.0,
        Rgba([242, 236, 232, 215]),
        &safe_track,
    );

    // Right column: @handle, mood, ID badge, bio line, @friends, subtle footer telemetry
    let raw_handle = record
        .handle
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(&record.display_name);
    let handle_text = format!("@{}", raw_handle.trim().trim_start_matches('@').to_lowercase().replace(' ', "."));
    let safe_handle = fit_text(&bold_font, 46.0, &handle_text, 550.0);
    draw_text(
        &mut img,
        &bold_font,
        46.0,
        326.0,
        104.0,
        Rgba([250, 246, 242, 250]),
        &safe_handle,
    );

    let mood_text = record
        .mood
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(guild_name);
    let safe_mood = fit_text(&reg_font, 22.0, mood_text, 520.0);
    draw_text(
        &mut img,
        &reg_font,
        22.0,
        328.0,
        138.0,
        Rgba([242, 236, 232, 185]),
        &safe_mood,
    );

    let id_label = format!("ID: {}", record.id);
    let id_w = (text_width(&reg_font, 17.0, &id_label) + 32.0).clamp(140.0, 320.0) as u32;
    fill_rounded_rect(&mut img, 326, 156, id_w, 34, 11.0, Rgba([16, 13, 18, 120]));
    stroke_rounded_rect(&mut img, 326, 156, id_w, 34, 11.0, Rgba([255, 255, 255, 45]));
    draw_text(
        &mut img,
        &reg_font,
        17.0,
        342.0,
        179.0,
        Rgba([248, 244, 240, 235]),
        &id_label,
    );

    let bio_text = record
        .status_text
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("Настрой статус и карточку через /set_profile");
    let safe_bio = fit_text(&reg_font, 19.0, bio_text, 560.0);
    draw_text(
        &mut img,
        &reg_font,
        19.0,
        328.0,
        226.0,
        Rgba([248, 245, 242, 240]),
        &safe_bio,
    );

    // Friends @handles row
    let mut chip_x = 326_u32;
    for friend in record.friends.iter().take(3) {
        let f_handle = format!(
            "@{}",
            friend
                .display_name
                .trim()
                .trim_start_matches('@')
                .to_lowercase()
                .replace(' ', ".")
        );
        let safe_f = fit_text(&reg_font, 17.0, &f_handle, 165.0);
        let chip_w = (text_width(&reg_font, 17.0, &safe_f) + 30.0) as u32;
        if chip_x + chip_w > CARD_W - 64 {
            break;
        }
        fill_rounded_rect(&mut img, chip_x, 252, chip_w, 36, 18.0, Rgba([255, 255, 255, 36]));
        stroke_rounded_rect(&mut img, chip_x, 252, chip_w, 36, 18.0, Rgba([255, 255, 255, 78]));
        draw_text(
            &mut img,
            &reg_font,
            17.0,
            chip_x as f32 + 15.0,
            276.0,
            Rgba([250, 246, 244, 238]),
            &safe_f,
        );
        chip_x += chip_w + 10;
    }

    // Subtle footer line for rank, level and currency
    let rank_str = rank_pos.map(|r| format!("#{r} · ")).unwrap_or_default();
    let footer = format!(
        "{}Lv. {} · {} {} · {} msg",
        rank_str, record.level, record.balance, currency_name, record.messages
    );
    let safe_footer = fit_text(&reg_font, 15.0, &footer, 560.0);
    draw_text(
        &mut img,
        &reg_font,
        15.0,
        328.0,
        324.0,
        Rgba([240, 234, 230, 170]),
        &safe_footer,
    );

    encode_png(img)
}
