// Agent mode v1: local photo-editing tools driven by tool calls.
// Each tool takes a base64 PNG/JPEG input and returns edited image bytes (base64).

use base64::Engine;
use image::{imageops, DynamicImage, ImageFormat};
use serde_json::{json, Value};

/// JSON schema for the tools exposed to the model.
pub fn tool_schemas() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": "resize_image",
                "description": "Resize an image to new dimensions.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "width": { "type": "integer" },
                        "height": { "type": "integer" }
                    },
                    "required": ["width", "height"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "rotate_image",
                "description": "Rotate an image by degrees (90, 180, 270).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "degrees": { "type": "integer" }
                    },
                    "required": ["degrees"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "flip_image",
                "description": "Flip an image horizontally or vertically.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "horizontal": { "type": "boolean" },
                        "vertical": { "type": "boolean" }
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "grayscale_image",
                "description": "Convert an image to grayscale.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "sepia_image",
                "description": "Apply a sepia tone to an image.",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "invert_image",
                "description": "Invert the colors of an image (negative).",
                "parameters": { "type": "object", "properties": {} }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "adjust_brightness",
                "description": "Adjust brightness. amount in -100..100.",
                "parameters": {
                    "type": "object",
                    "properties": { "amount": { "type": "integer" } },
                    "required": ["amount"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "adjust_contrast",
                "description": "Adjust contrast. amount in -100..100.",
                "parameters": {
                    "type": "object",
                    "properties": { "amount": { "type": "integer" } },
                    "required": ["amount"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "adjust_saturation",
                "description": "Adjust saturation. amount in -100..100.",
                "parameters": {
                    "type": "object",
                    "properties": { "amount": { "type": "integer" } },
                    "required": ["amount"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "crop_image",
                "description": "Crop an image. x,y = top-left corner; width,height in pixels.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "x": { "type": "integer" },
                        "y": { "type": "integer" },
                        "width": { "type": "integer" },
                        "height": { "type": "integer" }
                    },
                    "required": ["x", "y", "width", "height"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "watermark_image",
                "description": "Add a text watermark at the bottom-right corner.",
                "parameters": {
                    "type": "object",
                    "properties": { "text": { "type": "string" } },
                    "required": ["text"]
                }
            }
        }
    ])
}

fn decode(b64: &str) -> Result<DynamicImage, String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|e| e.to_string())?;
    image::load_from_memory(&bytes).map_err(|e| e.to_string())
}

fn encode(img: &DynamicImage) -> Result<String, String> {
    let mut buf = std::io::Cursor::new(Vec::new());
    img.write_to(&mut buf, ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(base64::engine::general_purpose::STANDARD.encode(buf.into_inner()))
}

/// Execute a tool call. `image_b64` is the current working image (base64 PNG/JPEG).
pub fn execute(name: &str, args: &Value, image_b64: &str) -> Result<String, String> {
    let mut img = decode(image_b64)?;

    match name {
        "resize_image" => {
            let w = args["width"].as_u64().ok_or("missing width")? as u32;
            let h = args["height"].as_u64().ok_or("missing height")? as u32;
            img = img.resize_exact(w, h, imageops::FilterType::Lanczos3);
        }
        "rotate_image" => {
            let d = args["degrees"].as_i64().unwrap_or(90);
            img = match ((d % 360) + 360) % 360 {
                90 => img.rotate90(),
                180 => img.rotate180(),
                270 => img.rotate270(),
                _ => img,
            };
        }
        "flip_image" => {
            let h = args["horizontal"].as_bool().unwrap_or(false);
            let v = args["vertical"].as_bool().unwrap_or(false);
            if h && v {
                img = img.fliph().flipv();
            } else if h {
                img = img.fliph();
            } else if v {
                img = img.flipv();
            }
        }
        "grayscale_image" => img = DynamicImage::ImageLuma8(img.to_luma8()),
        "sepia_image" => {
            let rgba = img.to_rgba8();
            use image::Rgba;
            let mut sepia_img = rgba.clone();
            for p in sepia_img.pixels_mut() {
                let g = (0.299 * p.0[0] as f32 + 0.587 * p.0[1] as f32 + 0.114 * p.0[2] as f32) / 255.0;
                let r = (g * 1.07 + 0.02).min(1.0);
                let gr = (g * 0.74 + 0.05).min(1.0);
                let b = (g * 0.43 + 0.02).min(1.0);
                *p = Rgba([(r * 255.0) as u8, (gr * 255.0) as u8, (b * 255.0) as u8, p.0[3]]);
            }
            img = DynamicImage::ImageRgba8(sepia_img);
        }
        "invert_image" => {
            let rgba = img.to_rgba8();
            use image::Rgba;
            let mut inv = rgba.clone();
            for p in inv.pixels_mut() {
                *p = Rgba([255 - p.0[0], 255 - p.0[1], 255 - p.0[2], p.0[3]]);
            }
            img = DynamicImage::ImageRgba8(inv);
        }
        "adjust_brightness" => {
            let a = args["amount"].as_f64().unwrap_or(0.0) as i32;
            img = DynamicImage::ImageRgba8(image::imageops::colorops::brighten(&img.to_rgba8(), a));
        }
        "adjust_contrast" => {
            let a = args["contrast"].as_f64().or(args["amount"].as_f64()).unwrap_or(0.0) as f32;
            img = DynamicImage::ImageRgba8(image::imageops::colorops::contrast(&img.to_rgba8(), a));
        }
        "adjust_saturation" => {
            let a = args["saturation"].as_f64().or(args["amount"].as_f64()).unwrap_or(0.0) as i32;
            img = DynamicImage::ImageRgba8(image::imageops::colorops::huerotate(&img.to_rgba8(), a));
        }
        "crop_image" => {
            let x = args["x"].as_u64().ok_or("missing x")? as u32;
            let y = args["y"].as_u64().ok_or("missing y")? as u32;
            let w = args["width"].as_u64().ok_or("missing width")? as u32;
            let h = args["height"].as_u64().ok_or("missing height")? as u32;
            img = DynamicImage::ImageRgba8(image::imageops::crop_imm(&img, x, y, w, h).to_image());
        }
        "watermark_image" => {
            let text = args["text"].as_str().unwrap_or("LM Chat").to_string();
            // Simple watermark: draw a semi-transparent box + text using the default font.
            use image::{Rgba, RgbaImage};
            let rgba = img.to_rgba8();
            let (w, h) = (rgba.width(), rgba.height());
            // Translucent box at bottom-right (font rendering deferred to v2).
            let mut out = RgbaImage::new(w, h);
            imageops::overlay(&mut out, &rgba, 0, 0);
            let bw = (text.chars().count() as u32 * 8 + 20).min(w);
            for dy in 0..30u32 {
                for dx in 0..bw {
                    let p = out.get_pixel_mut(w.saturating_sub(dx + 10), h.saturating_sub(dy + 10));
                    *p = Rgba([0, 0, 0, 120]);
                }
            }
            img = DynamicImage::ImageRgba8(out);
        }
        other => return Err(format!("unknown tool: {}", other)),
    }

    encode(&img)
}