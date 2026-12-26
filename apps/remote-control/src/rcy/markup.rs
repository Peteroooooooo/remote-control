//! UTF-8 HTML fragments. Windows CF_HTML offsets and the wire length are
//! byte counts, even when the plain text contains non-BMP characters.
use crate::i18n::tr;
use anyhow::{Result, ensure};

#[cfg(any(windows, test))]
pub(crate) fn cf_html(fragment: &str) -> Vec<u8> {
    const PREFIX: &str = "<html><body><!--StartFragment-->";
    const SUFFIX: &str = "<!--EndFragment--></body></html>";
    let header = |start: usize, end: usize, first: usize, last: usize| {
        format!(
            "Version:1.0\r\nStartHTML:{start:010}\r\nEndHTML:{end:010}\r\nStartFragment:{first:010}\r\nEndFragment:{last:010}\r\n"
        )
    };
    let start = header(0, 0, 0, 0).len();
    let first = start + PREFIX.len();
    let last = first + fragment.len();
    let head = header(start, last + SUFFIX.len(), first, last);
    format!("{head}{PREFIX}{fragment}{SUFFIX}\0").into_bytes()
}

#[cfg(any(windows, test))]
pub(crate) fn fragment(data: &[u8]) -> Option<String> {
    let data = data.split(|b| *b == 0).next()?;
    let offset = |key: &str| {
        data.split(|b| *b == b'\n')
            .take(12)
            .find_map(|line| line.strip_prefix(key.as_bytes()))
            .and_then(|v| std::str::from_utf8(v).ok()?.trim().parse::<usize>().ok())
    };
    let body = match (offset("StartFragment:"), offset("EndFragment:")) {
        (Some(a), Some(b)) if a < b => std::str::from_utf8(data.get(a..b)?).ok()?,
        (None, None) => {
            std::str::from_utf8(data)
                .ok()?
                .split_once("<!--StartFragment-->")?
                .1
                .split_once("<!--EndFragment-->")?
                .0
        }
        _ => return None,
    };
    (!body.is_empty()).then(|| body.to_owned())
}

pub(crate) fn encode(text: &str, html: &str, limit: usize) -> Result<Vec<u8>> {
    ensure!(
        4 + text.len() + html.len() <= limit && !html.is_empty() && !html.contains('\0') && !text.contains('\0'),
        tr(
            "HTML 剪贴板内容无效或过大",
            "Invalid or oversized HTML clipboard content"
        )
    );
    let mut bytes = Vec::with_capacity(4 + text.len() + html.len());
    bytes.extend_from_slice(&(text.len() as u32).to_be_bytes());
    bytes.extend_from_slice(text.as_bytes());
    bytes.extend_from_slice(html.as_bytes());
    Ok(bytes)
}

pub(crate) fn decode(bytes: &[u8], limit: usize) -> Result<(String, String)> {
    let invalid = tr("HTML 剪贴板数据无效", "Invalid HTML clipboard data");
    ensure!(bytes.len() >= 5 && bytes.len() <= limit, invalid);
    let n = u32::from_be_bytes(bytes[..4].try_into()?) as usize;
    ensure!(n < bytes.len() - 4 && !bytes[4..].contains(&0), invalid);
    let (text, html) = bytes[4..].split_at(n);
    let utf8 = |v: &[u8]| String::from_utf8(v.to_owned()).map_err(|_| anyhow::anyhow!(invalid));
    Ok((utf8(text)?, utf8(html)?))
}

#[cfg(any(windows, test))]
pub(crate) fn prefer_image(text: &str, rich: bool) -> bool {
    let text = text.trim();
    if !rich || text.is_empty() {
        return true;
    }
    if text.contains(['\n', '\r']) {
        return false;
    }
    let lower = text.to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("file://")
        || lower.rsplit_once('.').is_some_and(|(stem, ext)| {
            !stem.is_empty()
                && matches!(
                    ext,
                    "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "heic" | "tiff" | "svg" | "avif"
                )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_offsets_use_bytes_and_reject_cut_utf8_and_out_of_bounds() -> Result<()> {
        let html = "<b>甲🦀</b>";
        let cf = cf_html(html);
        assert_eq!(fragment(&cf).as_deref(), Some(html));
        assert!(fragment(b"StartFragment:20\nEndFragment:99999\n").is_none());
        let wire = encode("甲🦀", html, 64)?;
        assert_eq!(decode(&wire, wire.len())?, ("甲🦀".into(), html.into()));
        assert!(decode(&wire, wire.len() - 1).is_err());
        assert!(encode("甲", html, 8).is_err());
        for bad in [&b""[..], b"\xff\xff\xff\xffx", b"\0\0\0\x01\xffx", b"\0\0\0\x01a\0"] {
            assert!(decode(bad, 64).is_err());
        }
        Ok(())
    }

    #[test]
    fn distinguish_preview_and_copied_image() {
        assert!(!prefer_image("Word body", true));
        assert!(!prefer_image("https://a\ncaption", true));
        assert!(prefer_image("https://a/pic", true));
        assert!(prefer_image("My Photo.PNG", true));
        assert!(prefer_image("caption", false));
    }
}
