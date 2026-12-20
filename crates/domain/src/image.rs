//! Images in messages.

use std::sync::Arc;

/// Larger images are not sent.
pub const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;

#[derive(Clone, PartialEq)]
pub struct Image {
    pub format: ImageFormat,
    pub data: Arc<[u8]>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} of {} bytes", self.format, self.data.len())
    }
}

/// The formats that Claude reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
    Gif,
    Webp,
}

#[derive(Debug, PartialEq, thiserror::Error)]
pub enum ImageError {
    #[error("Only PNG, JPEG, GIF and WebP images can be attached")]
    Format,
    #[error("The image is larger than 5 MB")]
    TooLarge,
}

impl ImageFormat {
    /// The format by the first bytes of a file, whatever its name says.
    pub fn detect(data: &[u8]) -> Option<Self> {
        match data {
            [0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n', ..] => Some(Self::Png),
            [0xff, 0xd8, 0xff, ..] => Some(Self::Jpeg),
            [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Some(Self::Gif),
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'E',
                b'B',
                b'P',
                ..,
            ] => Some(Self::Webp),
            _ => None,
        }
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }
}

impl Image {
    pub fn new(data: Vec<u8>) -> Result<Self, ImageError> {
        let format = ImageFormat::detect(&data).ok_or(ImageError::Format)?;
        if data.len() > MAX_IMAGE_BYTES {
            return Err(ImageError::TooLarge);
        }
        Ok(Self {
            format,
            data: data.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_formats_by_their_bytes() {
        for (data, format) in [
            (&b"\x89PNG\r\n\x1a\n.."[..], ImageFormat::Png),
            (b"\xff\xd8\xff\xe0", ImageFormat::Jpeg),
            (b"GIF89a..", ImageFormat::Gif),
            (b"RIFF\x01\x02\x03\x04WEBP", ImageFormat::Webp),
        ] {
            assert_eq!(Image::new(data.into()).unwrap().format, format);
        }
        for data in [&b""[..], b"BM..", b"RIFF....WAVE", b"<svg/>"] {
            assert_eq!(Image::new(data.into()), Err(ImageError::Format));
        }
    }

    #[test]
    fn refuses_large_images() {
        let mut data = b"GIF89a".to_vec();
        data.resize(MAX_IMAGE_BYTES, 0);
        assert!(Image::new(data.clone()).is_ok());
        data.push(0);
        assert_eq!(Image::new(data), Err(ImageError::TooLarge));
    }
}
