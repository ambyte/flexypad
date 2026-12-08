//! Markdown preview helpers: where an image referenced by the document is loaded from.

use std::path::Path;
use std::sync::Arc;

use data_url::DataUrl;
use gpui_kit::{Image, ImageFormat, ImageSource, SharedUri};

use crate::links::local_path;

/// Resolve an image URL of a Markdown document: inline `data:` images are decoded, web URLs
/// go to the HTTP client, anything else is a file path relative to the document folder.
pub fn image_source(url: &SharedUri, base: Option<&Path>) -> ImageSource {
    let raw: &str = url.as_ref();
    if raw.starts_with("data:") {
        return match data_url_image(raw) {
            Some(image) => ImageSource::Image(image),
            None => url.clone().into(),
        };
    }
    if raw.starts_with("http://") || raw.starts_with("https://") {
        return url.clone().into();
    }
    match local_path(raw, base) {
        Some(path) => ImageSource::from(path),
        None => url.clone().into(),
    }
}

fn data_url_image(url: &str) -> Option<Arc<Image>> {
    let data_url = DataUrl::process(url).ok()?;
    let mime = data_url.mime_type();
    let format = ImageFormat::from_mime_type(&format!("{}/{}", mime.type_, mime.subtype))?;
    let (bytes, _fragment) = data_url.decode_to_vec().ok()?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[core::prelude::v1::test]
    fn web_and_data_urls_are_not_paths() {
        let web = SharedUri::from("https://img.shields.io/badge/a-b-blue");
        assert!(matches!(
            image_source(&web, Some(Path::new("."))),
            ImageSource::Resource(gpui_kit::Resource::Uri(_))
        ));
        let png = "data:image/png;base64,iVBORw0KGgo=";
        assert!(matches!(
            image_source(&SharedUri::from(png), None),
            ImageSource::Image(_)
        ));
    }
}
