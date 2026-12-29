//! One JPEG of the page, by WebView2's CapturePreview into an in-memory stream.

use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::CapturePreviewCompletedHandler;
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::Com::StructuredStorage::{CreateStreamOnHGlobal, GetHGlobalFromStream};
use windows::Win32::System::Com::{IStream, STATFLAG_NONAME, STATSTG};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};

pub type Done = Box<dyn FnOnce(Option<Vec<u8>>)>;

pub fn jpeg(webview: &ICoreWebView2, done: Done) -> windows::core::Result<()> {
    let stream: IStream = unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true)? };
    let kept = stream.clone();
    let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
        let bytes = result.ok().and_then(|_| read_all(&kept));
        done(bytes);
        Ok(())
    }));
    unsafe { webview.CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_JPEG, &stream, &handler) }
}

fn read_all(stream: &IStream) -> Option<Vec<u8>> {
    unsafe {
        let mut stat = STATSTG::default();
        stream.Stat(&mut stat, STATFLAG_NONAME).ok()?;
        let len = stat.cbSize as usize;
        if len == 0 {
            return None;
        }
        let global = GetHGlobalFromStream(stream).ok()?;
        let ptr = GlobalLock(global) as *const u8;
        if ptr.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr, len).to_vec();
        let _ = GlobalUnlock(global);
        Some(bytes)
    }
}


/// Read the encoded JPEG's actual output dimensions without decoding the image.
pub fn jpeg_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return None;
    }
    let mut i = 2usize;
    while i + 1 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() { break; }
        let marker = bytes[i];
        i += 1;
        // Standalone markers have no length field.
        if marker == 0xD9 || marker == 0xD8 { continue; }
        if marker == 0x01 || (0xD0..=0xD7).contains(&marker) { continue; }
        if i + 1 >= bytes.len() { break; }
        let segment_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if segment_len < 2 || i + segment_len > bytes.len() { break; }
        // Baseline, extended sequential, progressive, lossless and differential SOF markers.
        let is_sof = matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF);
        if is_sof && segment_len >= 7 {
            let height = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u32;
            let width = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            if width > 0 && height > 0 { return Some((width, height)); }
            return None;
        }
        i += segment_len;
    }
    None
}

/// Decodes the standard base64 payload WebView2's CDP `Page.screencastFrame` event
/// carries in its `data` field. Chrome emits padded, whitespace-free base64.
pub fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    let mut padding = 0u32;
    for &c in bytes {
        if c == b'=' {
            padding += 1;
            if padding > 2 {
                return None;
            }
            continue;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        if padding > 0 {
            return None;
        }
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = (acc << 6) | value as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            if bits == 0 {
                acc = 0;
            } else {
                acc &= (1u32 << bits) - 1;
            }
        }
    }
    // A single leftover character (6 bits) is not a valid base64 payload.
    if bits >= 6 {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_base64_screencast_payload() {
        assert_eq!(base64_decode("SGVsbG8=").as_deref(), Some(b"Hello".as_slice()));
        assert_eq!(base64_decode("AAEC/w==").as_deref(), Some(&[0u8, 1, 2, 255][..]));
        assert_eq!(base64_decode("not base64!!"), None);
    }

    #[test]
    fn reads_baseline_jpeg_dimensions() {
        // Minimal JPEG header with SOF0 dimensions 1039x1809.
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08,
            0x07, 0x11, 0x04, 0x0F, 0x01, 0x01, 0x11, 0x00,
            0xFF, 0xD9,
        ];
        assert_eq!(jpeg_dimensions(&jpeg), Some((1039, 1809)));
    }

    #[test]
    fn rejects_non_jpeg_or_missing_sof() {
        assert_eq!(jpeg_dimensions(b"not jpeg"), None);
        assert_eq!(jpeg_dimensions(&[0xFF, 0xD8, 0xFF, 0xD9]), None);
    }
}
