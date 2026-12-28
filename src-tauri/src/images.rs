// Images inside messages. They are stored in the text as markdown with a data URL:
// ![image 1](data:image/png;base64,...)

use base64::{engine::general_purpose::STANDARD, Engine};
use image::DynamicImage;
use serde_json::{json, Value};

/// Separate a message into its text and the data URLs of its images.
pub fn split(content: &str) -> (String, Vec<&str>) {
    const START: &str = "![image ";
    let (mut text, mut urls, mut rest) = (String::new(), Vec::new(), content);
    while let Some(at) = rest.find(START) {
        let tail = &rest[at..];
        let url = tail
            .find("](data:image/")
            .filter(|i| tail[START.len()..*i].bytes().all(|b| b.is_ascii_digit()))
            .and_then(|i| Some((i + 2, i + tail[i..].find(')')?)));
        match url {
            Some((from, to)) => {
                text.push_str(&rest[..at]);
                urls.push(&tail[from..to]);
                rest = &tail[to + 1..];
            }
            None => {
                text.push_str(&rest[..at + START.len()]);
                rest = &tail[START.len()..];
            }
        }
    }
    text.push_str(rest);
    (text.trim().to_string(), urls)
}

/// A message in the format the API expects. Only user messages can carry images;
/// elsewhere, or if the model can't see them, a note takes their place.
pub fn api_message(role: &str, content: &str, see_images: bool) -> Value {
    let (text, urls) = split(content);
    if urls.is_empty() {
        return json!({ "role": role, "content": content });
    }
    if role != "user" || !see_images {
        return json!({ "role": role, "content": format!("{text}\n[image]").trim_start() });
    }
    let mut parts = Vec::new();
    if !text.is_empty() {
        parts.push(json!({ "type": "text", "text": text }));
    }
    parts.extend(urls.iter().map(|url| json!({ "type": "image_url", "image_url": { "url": url } })));
    json!({ "role": role, "content": parts })
}

pub fn bytes(data_url: &str) -> Result<Vec<u8>, String> {
    let (_, b64) = data_url.split_once(";base64,").ok_or("not an image")?;
    STANDARD.decode(b64).map_err(|e| e.to_string())
}

/// None if it is not a kind of image that chats can show and models can read.
pub fn data_url(bytes: &[u8]) -> Option<String> {
    use image::ImageFormat::{Gif, Jpeg, Png, WebP};
    let format = image::guess_format(bytes).ok().filter(|f| [Png, Jpeg, Gif, WebP].contains(f))?;
    Some(format!("data:{};base64,{}", format.to_mime_type(), STANDARD.encode(bytes)))
}

pub fn decode(data_url: &str) -> Result<DynamicImage, String> {
    image::load_from_memory(&bytes(data_url)?).map_err(|e| format!("could not read the image: {e}"))
}

pub fn to_markdown(img: &DynamicImage) -> Result<String, String> {
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(format!("![image 1](data:image/png;base64,{})", STANDARD.encode(png.into_inner())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_text_and_images() {
        let msg = "look ![image x] here\n\n![image 1](data:image/png;base64,AA==)\n![image 2](data:image/jpeg;base64,BB==)";
        let (text, urls) = split(msg);
        assert_eq!(text, "look ![image x] here");
        assert_eq!(urls, ["data:image/png;base64,AA==", "data:image/jpeg;base64,BB=="]);
        assert_eq!(split("你好 ![image 1](http://x)").1.len(), 0);
    }

    #[test]
    fn api_messages() {
        let msg = "hi\n\n![image 1](data:image/png;base64,AA==)";
        let sent = api_message("user", msg, true);
        assert_eq!(sent["content"][0]["text"], "hi");
        assert_eq!(sent["content"][1]["image_url"]["url"], "data:image/png;base64,AA==");
        assert_eq!(api_message("user", msg, false)["content"], "hi\n[image]");
        assert_eq!(api_message("assistant", msg, true)["content"], "hi\n[image]");
        assert_eq!(api_message("user", " as is ", true)["content"], " as is ");
    }

    #[test]
    fn image_round_trip() {
        let img = DynamicImage::new_rgb8(3, 2);
        let markdown = to_markdown(&img).unwrap();
        let back = decode(split(&markdown).1[0]).unwrap();
        assert_eq!((back.width(), back.height()), (3, 2));
    }
}
