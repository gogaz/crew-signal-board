//! Images pasted in the page texts: written under `uploads/`, read for the page.

use crate::config::Paths;
use crate::{agents, AppError, Result};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

/// Maximum size of a sent image.
pub const MAX_BYTES: usize = 10 * 1024 * 1024;

/// Accepted types: MIME type and extension of the written file.
const TYPES: [(&str, &str); 4] = [
    ("image/png", "png"),
    ("image/jpeg", "jpg"),
    ("image/webp", "webp"),
    ("image/gif", "gif"),
];

/// Extension of an accepted MIME type (parameters ignored).
pub fn ext_of(content_type: &str) -> Option<&'static str> {
    let mime = content_type.split(';').next()?.trim().to_ascii_lowercase();
    TYPES.iter().find(|(m, _)| *m == mime).map(|(_, e)| *e)
}

/// Extension read from the first bytes: the content decides, not the client.
fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else {
        None
    }
}

/// Writes an image under `uploads/<32 hex>.<ext>` (name drawn by the server) and returns its path
/// relative to the root. The content must be of the declared type.
pub fn save(paths: &Paths, content_type: &str, bytes: &[u8]) -> Result<String> {
    let declared = ext_of(content_type)
        .ok_or_else(|| AppError::usage("type refused: png, jpeg, webp or gif"))?;
    if bytes.len() > MAX_BYTES {
        return Err(AppError::usage("image too large: 10 MB at most"));
    }
    if sniff(bytes) != Some(declared) {
        return Err(AppError::usage(
            "the content is not an image of the declared type (png, jpeg, webp or gif)",
        ));
    }
    let dir = paths.uploads();
    std::fs::create_dir_all(&dir)?;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    let name = format!("{}.{declared}", agents::random_hex(16)?);
    let tmp = dir.join(format!(".{name}.tmp"));
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(&tmp, dir.join(&name))?;
    Ok(format!("uploads/{name}"))
}

/// Content and MIME type of `uploads/<name>`, if the name is that of an image written by `save`.
pub fn read(paths: &Paths, name: &str) -> Option<(Vec<u8>, &'static str)> {
    let (stem, ext) = name.split_once('.')?;
    if stem.len() != 32 || !stem.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return None;
    }
    let mime = TYPES.iter().find(|(_, e)| *e == ext).map(|(m, _)| *m)?;
    let bytes = std::fs::read(paths.uploads().join(name)).ok()?;
    Some((bytes, mime))
}

/// True if the text cites an image of `uploads/`.
pub fn cites_image(text: &str) -> bool {
    text.contains("](uploads/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn types_and_sniffing() {
        assert_eq!(ext_of("image/PNG; charset=x"), Some("png"));
        assert_eq!(ext_of("image/svg+xml"), None);
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\nrest"), Some("png"));
        assert_eq!(sniff(b"RIFF\0\0\0\0WEBPVP8 "), Some("webp"));
        assert_eq!(sniff(b"<svg onload=x>"), None);
    }

    #[test]
    fn save_then_read() {
        let dir = std::env::temp_dir().join(format!("csb-uploads-{}", std::process::id()));
        let paths = Paths::new(Some(dir.clone()));
        std::fs::create_dir_all(&dir).unwrap();
        let png = b"\x89PNG\r\n\x1a\nxxxx";
        let rel = save(&paths, "image/png", png).unwrap();
        let name = rel.strip_prefix("uploads/").unwrap();
        assert_eq!(read(&paths, name), Some((png.to_vec(), "image/png")));
        let mode = std::fs::metadata(dir.join(&rel))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        assert!(
            save(&paths, "image/jpeg", png).is_err(),
            "wrong declared type"
        );
        assert!(save(&paths, "text/html", png).is_err());
        assert!(read(&paths, "../board.db").is_none());
        assert!(read(&paths, &name.replace(".png", ".svg")).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
