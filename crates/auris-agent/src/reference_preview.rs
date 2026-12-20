//! Local attachment decoding shared by the desktop and Android conversation views.

use std::{io::Read, path::Path, sync::Arc};

use auris_session::{midi_reference::MidiReference, prelude::AudioBuffer};

use crate::{AttachmentKind, attachment_kind};

/// The local preview of a selected attachment, independent of the model and UI toolkit.
pub enum AttachmentPreview {
    /// A bounded UTF-8 document.
    Text(String),
    /// One upright frame, stored in BGRA order for rendering.
    Picture(image::RgbaImage),
    /// Decoded PCM at the project's output rate, for local audition.
    Audio(Arc<AudioBuffer>),
    /// The same symbolic score sent by the agent's MIDI attachment handling.
    Midi(MidiReference),
}

/// Decode an authorized local file on a background worker without sending or importing it.
pub fn load_attachment_preview(path: &Path, rate: f64) -> Result<AttachmentPreview, String> {
    if !path.is_absolute() {
        return Err("Attachment path is not absolute".into());
    }
    match attachment_kind(path).ok_or("Unsupported file type")? {
        AttachmentKind::Midi => MidiReference::read(path).map(AttachmentPreview::Midi),
        AttachmentKind::Text => String::from_utf8(read_bounded(path, 256 * 1024)?)
            .map(AttachmentPreview::Text)
            .map_err(|e| e.to_string()),
        AttachmentKind::Image => decode_preview_picture(read_bounded(path, 32 * 1024 * 1024)?)
            .map(AttachmentPreview::Picture),
        AttachmentKind::Audio => {
            if std::fs::metadata(path).map_err(|e| e.to_string())?.len() > 512 * 1024 * 1024 {
                return Err("Audio exceeds the 512 MiB file limit".into());
            }
            auris_session::decode_audio(path, rate)
                .map(|audio| AttachmentPreview::Audio(Arc::new(audio)))
                .map_err(|e| e.to_string())
        }
    }
}

/// Decode an upright PNG, JPEG, WebP or GIF frame in BGRA order, at most 1024 pixels per side.
pub fn decode_preview_picture(bytes: Vec<u8>) -> Result<image::RgbaImage, String> {
    use image::ImageDecoder;

    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    image.apply_orientation(orientation);
    if image.width() > 1024 || image.height() > 1024 {
        image = image.thumbnail(1024, 1024);
    }
    let mut pixels = image.into_rgba8();
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Ok(pixels)
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("File is too large to preview".into());
    }
    Ok(bytes)
}
