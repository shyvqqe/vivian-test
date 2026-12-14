use crate::models::MemberRecord;
use ab_glyph::{point, Font, FontRef, PxScale, ScaleFont};
use image::imageops::FilterType;
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
use std::sync::OnceLock;
use std::time::Duration;

const CARD_W: u32 = 900;
const CARD_H: u32 = 320;

static FONT_BYTES: OnceLock<Option<(Vec<u8>, Vec<u8>)>> = OnceLock::new();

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

fn create_base_canvas() -> RgbaImage {
    let mut img = RgbaImage::new(CARD_W, CARD_H);
    for y in 0..CARD_H {
        let ty = y as f32 / (CARD_H - 1) as f32;
        for x in 0..CARD_W {
            let tx = x as f32 / (CARD_W - 1) as f32;
            let diag = 0.55 * tx + 0.45 * ty;
            let r = (18.0 + diag * 16.0) as u8;
            let g = (15.0 + diag * 11.0) as u8;
            let b = (28.0 + diag * 22.0) as u8;
            img.put_pixel(x, y, Rgba([r, g, b, 255]));
        }
    }
    draw_glow(&mut img, 760.0, 62.0, 260.0, Rgba([154, 124, 232, 46]));
    draw_glow(&mut img, 150.0, 265.0, 220.0, Rgba([191, 176, 208, 34]));
    fill_rounded_rect(&mut img, 24, 24, CARD_W - 48, CARD_H - 48, 22.0, Rgba([26, 22, 38, 205]));
    stroke_rounded_rect(&mut img, 24, 24, CARD_W - 48, CARD_H - 48, 22.0, Rgba([191, 176, 208, 42]));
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
    fallback_char: char,
    bold_font: &FontRef<'_>,
) {
    let outer_r = radius + 5.0;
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
                let a = (220.0 * ring_cov).round() as u8;
                blend_pixel(img, px, py, Rgba([191, 176, 208, a]));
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
                    blend_pixel(img, px, py, Rgba([88, 70, 134, a]));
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
    draw_avatar_circle(&mut img, avatar.as_ref(), 144.0, 160.0, 74.0, initial, &bold_font);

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
        "Команды: /help · /profile · /play",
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

    let mut img = create_base_canvas();
    let initial = record.display_name.chars().next().unwrap_or('V');
    draw_avatar_circle(&mut img, avatar.as_ref(), 144.0, 160.0, 74.0, initial, &bold_font);

    let safe_name = fit_text(&bold_font, 36.0, &record.display_name, 390.0);
    draw_text(
        &mut img,
        &bold_font,
        36.0,
        252.0,
        96.0,
        Rgba([250, 248, 255, 255]),
        &safe_name,
    );

    let lvl_badge = format!("LVL {}", record.level);
    fill_rounded_rect(&mut img, 736, 62, 110, 38, 12.0, Rgba([154, 124, 232, 72]));
    let lvl_w = text_width(&bold_font, 20.0, &lvl_badge);
    draw_text(
        &mut img,
        &bold_font,
        20.0,
        736.0 + (110.0 - lvl_w) * 0.5,
        88.0,
        Rgba([236, 228, 255, 255]),
        &lvl_badge,
    );

    if let Some(rank) = rank_pos {
        let rank_label = format!("#{rank}");
        fill_rounded_rect(&mut img, 648, 62, 78, 38, 12.0, Rgba([44, 38, 64, 220]));
        let rw = text_width(&bold_font, 20.0, &rank_label);
        draw_text(
            &mut img,
            &bold_font,
            20.0,
            648.0 + (78.0 - rw) * 0.5,
            88.0,
            Rgba([191, 176, 208, 255]),
            &rank_label,
        );
    }

    let subtitle_raw = [
        record.mood.as_deref().unwrap_or("").trim(),
        record.status_text.as_deref().unwrap_or("").trim(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    let subtitle = if subtitle_raw.is_empty() {
        guild_name.to_string()
    } else {
        subtitle_raw
    };
    let safe_sub = fit_text(&reg_font, 20.0, &subtitle, 580.0);
    draw_text(
        &mut img,
        &reg_font,
        20.0,
        252.0,
        130.0,
        Rgba([188, 178, 214, 255]),
        &safe_sub,
    );

    let req = record.xp_required.max(1);
    let ratio = (record.xp_into as f32 / req as f32).clamp(0.0, 1.0);
    let xp_text = format!("XP: {} / {}", record.xp_into, req);
    draw_text(
        &mut img,
        &reg_font,
        18.0,
        252.0,
        168.0,
        Rgba([212, 202, 236, 255]),
        &xp_text,
    );

    let bar_x = 252_u32;
    let bar_y = 180_u32;
    let bar_w = 594_u32;
    let bar_h = 20_u32;
    fill_rounded_rect(&mut img, bar_x, bar_y, bar_w, bar_h, 10.0, Rgba([44, 38, 64, 235]));
    let fill_w = ((bar_w as f32) * ratio).round().clamp(16.0, bar_w as f32) as u32;
    if record.xp_into > 0 {
        fill_rounded_rect(
            &mut img,
            bar_x,
            bar_y,
            fill_w,
            bar_h,
            10.0,
            Rgba([162, 134, 236, 255]),
        );
    }

    let bal_label = fit_text(
        &bold_font,
        18.0,
        &format!("{} {}", record.balance, currency_name),
        196.0,
    );
    fill_rounded_rect(&mut img, 252, 222, 216, 42, 12.0, Rgba([40, 34, 58, 220]));
    draw_text(
        &mut img,
        &bold_font,
        18.0,
        268.0,
        249.0,
        Rgba([234, 224, 255, 255]),
        &bal_label,
    );

    fill_rounded_rect(&mut img, 480, 222, 180, 42, 12.0, Rgba([40, 34, 58, 220]));
    draw_text(
        &mut img,
        &reg_font,
        18.0,
        496.0,
        249.0,
        Rgba([206, 196, 230, 255]),
        &format!("Сообщ.: {}", record.messages),
    );

    fill_rounded_rect(&mut img, 672, 222, 174, 42, 12.0, Rgba([40, 34, 58, 220]));
    draw_text(
        &mut img,
        &reg_font,
        18.0,
        688.0,
        249.0,
        Rgba([206, 196, 230, 255]),
        &format!("Друзья: {}", record.friends.len()),
    );

    encode_png(img)
}
