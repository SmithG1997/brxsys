//! Reading `.brx` files: a zip with `manifest.json`, `image.tar` (`docker save` output) and the icon.

use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
};

use bytes::Bytes;
use futures_util::Stream;
use zip::ZipArchive;

use super::manifest::Manifest;

const MANIFEST_FILE: &str = "manifest.json";
const IMAGE_FILE: &str = "image.tar";
const MAX_MANIFEST_SIZE: u64 = 64 * 1024;
pub const MAX_ICON_SIZE: u64 = 1024 * 1024;

pub struct Package {
    pub manifest: Manifest,
    /// `manifest.json` as shipped.
    pub manifest_json: String,
    pub icon: Vec<u8>,
    pub icon_type: &'static str,
}

/// Reads and validates everything but the image. Blocking.
pub fn read(path: &Path) -> Result<Package, String> {
    let file = File::open(path).map_err(|err| format!("failed to open upload: {err}"))?;
    let mut zip =
        ZipArchive::new(file).map_err(|err| format!("not a valid .brx (zip) file: {err}"))?;

    let manifest_json = String::from_utf8(read_entry(&mut zip, MANIFEST_FILE, MAX_MANIFEST_SIZE)?)
        .map_err(|_| format!("{MANIFEST_FILE} is not valid UTF-8"))?;
    let manifest = Manifest::parse(&manifest_json)?;

    let icon_path = manifest.icon.trim_start_matches("./");
    let icon_type = icon_type(icon_path).ok_or_else(|| {
        format!("unsupported icon type {icon_path:?}: use .svg, .png, .webp or .jpg")
    })?;
    let icon = read_entry(&mut zip, icon_path, MAX_ICON_SIZE)?;

    zip.by_name(IMAGE_FILE)
        .map_err(|_| format!("{IMAGE_FILE} is missing from the package"))?;

    Ok(Package {
        manifest,
        manifest_json,
        icon,
        icon_type,
    })
}

fn read_entry(zip: &mut ZipArchive<File>, name: &str, max_size: u64) -> Result<Vec<u8>, String> {
    let entry = zip
        .by_name(name)
        .map_err(|_| format!("{name} is missing from the package"))?;
    if entry.size() > max_size {
        return Err(format!("{name} is too large (max {max_size} bytes)"));
    }
    let mut data = Vec::new();
    // `take` guards against a size header that lies.
    entry
        .take(max_size + 1)
        .read_to_end(&mut data)
        .map_err(|err| format!("failed to read {name}: {err}"))?;
    if data.len() as u64 > max_size {
        return Err(format!("{name} is too large (max {max_size} bytes)"));
    }
    Ok(data)
}

pub fn icon_type(path: &str) -> Option<&'static str> {
    let extension = path.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match extension.as_str() {
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "webp" => "image/webp",
        "jpg" | "jpeg" => "image/jpeg",
        _ => return None,
    })
}

/// Streams `image.tar` straight out of the zip, so it is never unpacked to disk.
/// The zip reader is synchronous, so it runs on a blocking thread and hands chunks over a channel.
pub fn image_stream(path: PathBuf) -> impl Stream<Item = io::Result<Bytes>> + Send + 'static {
    let (tx, rx) = tokio::sync::mpsc::channel::<io::Result<Bytes>>(4);
    tokio::task::spawn_blocking(move || {
        let result = (|| {
            let mut zip = ZipArchive::new(File::open(&path)?).map_err(io::Error::other)?;
            let mut entry = zip.by_name(IMAGE_FILE).map_err(io::Error::other)?;
            let mut buffer = vec![0; 256 * 1024];
            loop {
                let read = entry.read(&mut buffer)?;
                if read == 0 {
                    return Ok(());
                }
                if tx
                    .blocking_send(Ok(Bytes::copy_from_slice(&buffer[..read])))
                    .is_err()
                {
                    return Ok(()); // the receiver gave up
                }
            }
        })();
        if let Err(err) = result {
            let _ = tx.blocking_send(Err(err));
        }
    });
    futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|item| (item, rx))
    })
}
