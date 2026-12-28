// Image editing tools an agent can call. They work on a copy in memory; no file
// is touched.

use ab_glyph::{point, Font, FontVec, PxScale, ScaleFont};
use image::{imageops, DynamicImage, GenericImageView, Rgba, RgbaImage};
use serde_json::{json, Value};

const MAX_SIDE: f64 = 10_000.0;

/// (name, JSON type, description, required)
pub type Param = (&'static str, &'static str, &'static str, bool);

pub struct Tool {
    pub name: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub params: &'static [Param],
}

const X: Param = ("x", "integer", "Left edge in pixels", true);
const Y: Param = ("y", "integer", "Top edge in pixels", true);
const WIDTH: Param = ("width", "integer", "Width in pixels", true);
const HEIGHT: Param = ("height", "integer", "Height in pixels", true);
const COLOR: Param = ("color", "string", "Color name or #rrggbb", false);
const AMOUNT: Param = ("amount", "integer", "From -100 to 100", true);

pub const TOOLS: [Tool; 14] = [
    Tool { name: "crop_image", label: "Crop", description: "Keep only this area of the image.", params: &[X, Y, WIDTH, HEIGHT] },
    Tool { name: "resize_image", label: "Resize", description: "Resize the image. Leave out one side to keep the proportions.",
        params: &[("width", "integer", "New width in pixels", false), ("height", "integer", "New height in pixels", false)] },
    Tool { name: "hide_area", label: "Hide area", description: "Cover an area with a solid block. Use this for private information.", params: &[X, Y, WIDTH, HEIGHT, COLOR] },
    Tool { name: "blur_area", label: "Blur area", description: "Blur an area. Blurred text can sometimes be recovered, so use hide_area for private information.", params: &[X, Y, WIDTH, HEIGHT] },
    Tool { name: "draw_box", label: "Draw box", description: "Draw an outline around an area to point it out.", params: &[X, Y, WIDTH, HEIGHT, COLOR] },
    Tool { name: "add_text", label: "Add text", description: "Write text on the image. x and y are its top-left corner.",
        params: &[X, Y, ("text", "string", "Text to write", true), ("size", "integer", "Text height in pixels", false), COLOR] },
    Tool { name: "rotate_image", label: "Rotate", description: "Rotate clockwise.", params: &[("degrees", "integer", "90, 180 or 270", true)] },
    Tool { name: "flip_image", label: "Flip", description: "Mirror the image.",
        params: &[("horizontal", "boolean", "Swap left and right", false), ("vertical", "boolean", "Swap top and bottom", false)] },
    Tool { name: "adjust_brightness", label: "Brightness", description: "Make the image brighter or darker.", params: &[AMOUNT] },
    Tool { name: "adjust_contrast", label: "Contrast", description: "Raise or lower the contrast.", params: &[AMOUNT] },
    Tool { name: "adjust_saturation", label: "Saturation", description: "Make colors stronger or weaker.", params: &[AMOUNT] },
    Tool { name: "grayscale_image", label: "Grayscale", description: "Remove all color.", params: &[] },
    Tool { name: "sepia_image", label: "Sepia", description: "Apply a sepia tone.", params: &[] },
    Tool { name: "invert_image", label: "Invert", description: "Invert the colors.", params: &[] },
];

/// Tool definitions for the API. None if there are none.
pub fn schemas<'a>(tools: impl Iterator<Item = &'a Tool>) -> Option<Value> {
    let tools: Vec<Value> = tools
        .map(|t| {
            let props: serde_json::Map<_, _> =
                t.params.iter().map(|(n, ty, d, _)| (n.to_string(), json!({ "type": ty, "description": d }))).collect();
            let required: Vec<_> = t.params.iter().filter(|p| p.3).map(|p| p.0).collect();
            json!({ "type": "function", "function": {
                "name": t.name,
                "description": t.description,
                "parameters": { "type": "object", "properties": props, "required": required },
            }})
        })
        .collect();
    (!tools.is_empty()).then(|| Value::Array(tools))
}

/// Run a tool. Returns the new image and what was done, in words.
pub fn run(name: &str, args: &Value, img: &DynamicImage) -> Result<(DynamicImage, String), String> {
    let (iw, ih) = img.dimensions();
    Ok(match name {
        "crop_image" => {
            let a = area(args, img)?;
            (img.crop_imm(a.x, a.y, a.w, a.h), format!("Cropped to {} x {}", a.w, a.h))
        }
        "resize_image" => {
            let (w, h) = match (num(args, "width"), num(args, "height")) {
                (Ok(w), Ok(h)) => (w, h),
                (Ok(w), Err(_)) => (w, w * ih as f64 / iw as f64),
                (Err(_), Ok(h)) => (h * iw as f64 / ih as f64, h),
                (Err(e), Err(_)) => return Err(e),
            };
            let (w, h) = (w.round(), h.round());
            if w < 1.0 || h < 1.0 || w > MAX_SIDE || h > MAX_SIDE {
                return Err(format!("Each side must be between 1 and {MAX_SIDE} pixels."));
            }
            (img.resize_exact(w as u32, h as u32, imageops::FilterType::Lanczos3), format!("Resized to {w} x {h}"))
        }
        "hide_area" => {
            let a = area(args, img)?;
            let color = color(args, "black")?;
            let mut out = img.to_rgba8();
            a.fill(&mut out, color);
            (out.into(), format!("Covered an area of {} x {}", a.w, a.h))
        }
        "blur_area" => {
            let a = area(args, img)?;
            let mut out = img.to_rgba8();
            let part = imageops::crop_imm(&out, a.x, a.y, a.w, a.h).to_image();
            let blurred = imageops::fast_blur(&part, (a.w.min(a.h) as f32 / 8.0).clamp(4.0, 30.0));
            imageops::replace(&mut out, &blurred, a.x as i64, a.y as i64);
            (out.into(), format!("Blurred an area of {} x {}", a.w, a.h))
        }
        "draw_box" => {
            let a = area(args, img)?;
            let color = color(args, "red")?;
            let line = (iw.min(ih) / 200).max(3).min(a.w).min(a.h);
            let mut out = img.to_rgba8();
            for side in [
                Area { h: line, ..a },
                Area { y: a.y + a.h - line, h: line, ..a },
                Area { w: line, ..a },
                Area { x: a.x + a.w - line, w: line, ..a },
            ] {
                side.fill(&mut out, color);
            }
            (out.into(), format!("Drew a box of {} x {}", a.w, a.h))
        }
        "add_text" => {
            let text = args["text"].as_str().map(str::trim).filter(|t| !t.is_empty()).ok_or("text is missing")?;
            let (x, y) = (num(args, "x")?, num(args, "y")?);
            if x < 0.0 || y < 0.0 || x >= iw as f64 || y >= ih as f64 {
                return Err(outside(img));
            }
            let size = num(args, "size").unwrap_or((ih as f64 / 25.0).max(16.0)).clamp(6.0, 1000.0);
            // A line is about 1.2 times as high as its letters.
            let cut_off = y + 1.2 * size * text.lines().count() as f64 > ih as f64;
            let mut out = img.to_rgba8();
            draw_text(&mut out, &load_font()?, text, (x as f32, y as f32), size as f32, color(args, "red")?);
            let note = if cut_off { ", but the image is too short for all of it" } else { "" };
            (out.into(), format!("Added the text \"{text}\"{note}"))
        }
        "rotate_image" => match (num(args, "degrees")? as i64).rem_euclid(360) {
            90 => (img.rotate90(), "Rotated 90 degrees".into()),
            180 => (img.rotate180(), "Rotated 180 degrees".into()),
            270 => (img.rotate270(), "Rotated 270 degrees".into()),
            _ => return Err("degrees must be 90, 180 or 270".into()),
        },
        "flip_image" => {
            let flag = |key: &str| args[key].as_bool().unwrap_or(false);
            match (flag("horizontal"), flag("vertical")) {
                (true, true) => (img.rotate180(), "Flipped both ways".into()),
                (true, false) => (img.fliph(), "Flipped left to right".into()),
                (false, true) => (img.flipv(), "Flipped top to bottom".into()),
                (false, false) => return Err("set horizontal or vertical to true".into()),
            }
        }
        "adjust_brightness" => {
            let a = amount(args)?;
            (map_rgb(img, |c| c.map(|v| v + a)), format!("Changed brightness by {a}"))
        }
        "adjust_contrast" => {
            let a = amount(args)?;
            let factor = ((100.0 + a) / 100.0).powi(2);
            (map_rgb(img, |c| c.map(|v| (v - 127.5) * factor + 127.5)), format!("Changed contrast by {a}"))
        }
        "adjust_saturation" => {
            let a = amount(args)?;
            let mix = |c: [f32; 3]| c.map(|v| gray(c) + (v - gray(c)) * (1.0 + a / 100.0));
            (map_rgb(img, mix), format!("Changed saturation by {a}"))
        }
        "grayscale_image" => (map_rgb(img, |c| [gray(c); 3]), "Converted to grayscale".into()),
        "sepia_image" => {
            let tone = |c| [gray(c) * 1.07 + 5.0, gray(c) * 0.74 + 13.0, gray(c) * 0.43 + 5.0];
            (map_rgb(img, tone), "Applied a sepia tone".into())
        }
        "invert_image" => (map_rgb(img, |c| c.map(|v| 255.0 - v)), "Inverted the colors".into()),
        other => return Err(format!("There is no tool called {other}.")),
    })
}

#[derive(Clone, Copy)]
struct Area {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
}

impl Area {
    fn fill(&self, img: &mut RgbaImage, color: Rgba<u8>) {
        for y in self.y..self.y + self.h {
            for x in self.x..self.x + self.w {
                img.put_pixel(x, y, color);
            }
        }
    }
}

/// The requested area, cut off at the edges of the image.
fn area(args: &Value, img: &DynamicImage) -> Result<Area, String> {
    let (iw, ih) = (img.width() as f64, img.height() as f64);
    let (x, y) = (num(args, "x")?, num(args, "y")?);
    let (right, bottom) = ((x + num(args, "width")?).min(iw), (y + num(args, "height")?).min(ih));
    let (x, y) = (x.max(0.0).floor(), y.max(0.0).floor());
    if right - x < 1.0 || bottom - y < 1.0 {
        return Err(outside(img));
    }
    Ok(Area { x: x as u32, y: y as u32, w: (right - x) as u32, h: (bottom - y) as u32 })
}

fn outside(img: &DynamicImage) -> String {
    format!("That is outside the image, which is {} x {} pixels.", img.width(), img.height())
}

/// Models sometimes send numbers as strings.
pub fn num(args: &Value, key: &str) -> Result<f64, String> {
    let v = &args[key];
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|n| n.is_finite())
        .ok_or_else(|| format!("{key} must be a number"))
}

fn amount(args: &Value) -> Result<f32, String> {
    Ok(num(args, "amount")?.clamp(-100.0, 100.0) as f32)
}

fn color(args: &Value, default: &str) -> Result<Rgba<u8>, String> {
    let name = args["color"].as_str().map(|c| c.trim().to_lowercase()).filter(|c| !c.is_empty());
    let name = name.as_deref().unwrap_or(default);
    let rgb = match name {
        "black" => 0x000000,
        "white" => 0xffffff,
        "gray" | "grey" => 0x808080,
        "red" => 0xe5262b,
        "orange" => 0xff8c00,
        "yellow" => 0xffd400,
        "green" => 0x1fa84a,
        "blue" => 0x1e6fff,
        "purple" => 0x8e44ec,
        "pink" => 0xff5fa2,
        hex => hex
            .strip_prefix('#')
            .filter(|h| h.len() == 6)
            .and_then(|h| u32::from_str_radix(h, 16).ok())
            .ok_or_else(|| format!("Unknown color: {hex}. Use a basic color name or #rrggbb."))?,
    };
    let [_, r, g, b] = rgb.to_be_bytes();
    Ok(Rgba([r, g, b, 255]))
}

fn gray([r, g, b]: [f32; 3]) -> f32 {
    0.299 * r + 0.587 * g + 0.114 * b
}

/// Change the colors and leave transparency alone.
fn map_rgb(img: &DynamicImage, f: impl Fn([f32; 3]) -> [f32; 3]) -> DynamicImage {
    let mut out = img.to_rgba8();
    for p in out.pixels_mut() {
        let [r, g, b, a] = p.0;
        let [r, g, b] = f([r as f32, g as f32, b as f32]).map(|v| v.round().clamp(0.0, 255.0) as u8);
        p.0 = [r, g, b, a];
    }
    out.into()
}

fn load_font() -> Result<FontVec, String> {
    fonts()
        .iter()
        .find_map(|file| FontVec::try_from_vec(std::fs::read(file).ok()?).ok())
        .ok_or_else(|| "No font was found on this computer.".into())
}

#[cfg(windows)]
fn fonts() -> Vec<String> {
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    ["segoeui.ttf", "arial.ttf"].map(|file| format!("{dir}\\Fonts\\{file}")).into()
}

#[cfg(not(windows))]
fn fonts() -> Vec<String> {
    // The usual font of the desktop, then some that most distributions have.
    let usual = crate::terminal::program("fc-match").args(["-f", "%{file}", "sans-serif"]).output();
    let usual = usual.map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string()).unwrap_or_default();
    let others = ["truetype/dejavu/DejaVuSans.ttf", "truetype/liberation/LiberationSans-Regular.ttf", "truetype/noto/NotoSans-Regular.ttf", "dejavu-sans-fonts/DejaVuSans.ttf"];
    std::iter::once(usual).chain(others.map(|file| format!("/usr/share/fonts/{file}"))).collect()
}

fn draw_text(img: &mut RgbaImage, font: &FontVec, text: &str, (x, y): (f32, f32), size: f32, color: Rgba<u8>) {
    let scaled = font.as_scaled(PxScale::from(size));
    let mut baseline = y + scaled.ascent();
    for line in text.lines() {
        let mut pen = x;
        for ch in line.chars() {
            let id = font.glyph_id(ch);
            let glyph = id.with_scale_and_position(size, point(pen, baseline));
            pen += scaled.h_advance(id);
            let Some(outline) = font.outline_glyph(glyph) else { continue };
            let origin = outline.px_bounds().min;
            outline.draw(|gx, gy, cover| {
                let (px, py) = (origin.x as i64 + gx as i64, origin.y as i64 + gy as i64);
                if px < 0 || py < 0 || px >= img.width() as i64 || py >= img.height() as i64 {
                    return;
                }
                let pixel = img.get_pixel_mut(px as u32, py as u32);
                for i in 0..4 {
                    pixel.0[i] = (pixel.0[i] as f32 + (color.0[i] as f32 - pixel.0[i] as f32) * cover.min(1.0)).round() as u8;
                }
            });
        }
        baseline += scaled.height() + scaled.line_gap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Rgba<u8> = Rgba([200, 40, 40, 255]);

    fn picture() -> DynamicImage {
        RgbaImage::from_pixel(100, 60, RED).into()
    }

    fn edit(name: &str, args: Value) -> RgbaImage {
        run(name, &args, &picture()).unwrap().0.to_rgba8()
    }

    #[test]
    fn areas_are_limited_to_the_image() {
        assert_eq!(edit("crop_image", json!({ "x": 80, "y": 50, "width": 500, "height": 500 })).dimensions(), (20, 10));
        assert_eq!(edit("crop_image", json!({ "x": "-5", "y": 0, "width": "15", "height": 10.0 })).dimensions(), (10, 10));
        assert!(run("crop_image", &json!({ "x": 100, "y": 0, "width": 5, "height": 5 }), &picture()).is_err());
        assert!(run("crop_image", &json!({ "x": 0 }), &picture()).is_err());
    }

    #[test]
    fn resize_keeps_proportions_and_has_a_limit() {
        assert_eq!(edit("resize_image", json!({ "width": 50 })).dimensions(), (50, 30));
        for bad in [json!({ "width": 0, "height": 5 }), json!({ "width": 1_000_000, "height": 1_000_000 }), json!({})] {
            assert!(run("resize_image", &bad, &picture()).is_err());
        }
    }

    #[test]
    fn hide_and_box_change_the_right_pixels() {
        let area = json!({ "x": 10, "y": 10, "width": 20, "height": 20 });
        let hidden = edit("hide_area", area.clone());
        assert_eq!((hidden.get_pixel(10, 10).0, hidden.get_pixel(29, 29).0), ([0, 0, 0, 255], [0, 0, 0, 255]));
        assert_eq!((*hidden.get_pixel(9, 10), *hidden.get_pixel(30, 29)), (RED, RED));
        let boxed = edit("draw_box", json!({ "x": 10, "y": 10, "width": 20, "height": 20, "color": "#0000ff" }));
        assert_eq!(boxed.get_pixel(10, 10).0, [0, 0, 255, 255]);
        assert_eq!(*boxed.get_pixel(20, 20), RED);
    }

    #[test]
    fn text_is_drawn_inside_the_image() {
        let img = edit("add_text", json!({ "x": 5, "y": 5, "text": "Hi", "size": 30, "color": "white" }));
        assert!(img.enumerate_pixels().any(|(x, y, p)| x < 50 && y < 45 && p.0 == [255; 4]));
        assert_eq!(*img.get_pixel(90, 50), RED);
        edit("add_text", json!({ "x": 95, "y": 55, "text": "runs off the edge", "size": 40 }));
    }

    #[test]
    fn colors() {
        let p = *edit("adjust_saturation", json!({ "amount": -100 })).get_pixel(0, 0);
        assert!(p.0[0] == p.0[1] && p.0[1] == p.0[2]);
        assert_eq!(edit("adjust_contrast", json!({ "amount": -100 })).get_pixel(0, 0).0[3], 255);
        assert_eq!(edit("invert_image", json!({})).get_pixel(0, 0).0, [55, 215, 215, 255]);
        assert!(run("hide_area", &json!({ "x": 0, "y": 0, "width": 5, "height": 5, "color": "#zz" }), &picture()).is_err());
    }

    #[test]
    fn tool_definitions() {
        let offered = schemas(TOOLS.iter().take(1)).unwrap();
        assert_eq!(offered[0]["function"]["parameters"]["required"], json!(["x", "y", "width", "height"]));
        assert!(schemas([].iter()).is_none());
    }
}
