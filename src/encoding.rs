//! Detection, decoding and encoding of text files, plus line-ending helpers.
//!
//! Everything here is pure: no I/O, no GPUI. See the `flexypad-text-files` skill.

use crate::i18n::tr;
use std::borrow::Cow;

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::Encoding;
use serde::{Deserialize, Serialize};

const BINARY_SNIFF_LEN: usize = 8 * 1024;
const DETECT_SAMPLE_LEN: usize = 64 * 1024;

const BOM_UTF8: [u8; 3] = [0xEF, 0xBB, 0xBF];
const BOM_UTF16_LE: [u8; 2] = [0xFF, 0xFE];
const BOM_UTF16_BE: [u8; 2] = [0xFE, 0xFF];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextEncoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1251,
    Windows1252,
    Koi8R,
    Ibm866,
    Gbk,
    Big5,
    ShiftJis,
    EucKr,
}

impl TextEncoding {
    pub const ALL: [TextEncoding; 12] = [
        TextEncoding::Utf8,
        TextEncoding::Utf8Bom,
        TextEncoding::Utf16Le,
        TextEncoding::Utf16Be,
        TextEncoding::Windows1251,
        TextEncoding::Windows1252,
        TextEncoding::Koi8R,
        TextEncoding::Ibm866,
        TextEncoding::Gbk,
        TextEncoding::Big5,
        TextEncoding::ShiftJis,
        TextEncoding::EucKr,
    ];

    /// Short name for the status bar.
    pub fn short_label(self) -> &'static str {
        match self {
            TextEncoding::Utf8 => "UTF-8",
            TextEncoding::Utf8Bom => "UTF-8 BOM",
            TextEncoding::Utf16Le => "UTF-16 LE",
            TextEncoding::Utf16Be => "UTF-16 BE",
            TextEncoding::Windows1251 => "Windows-1251",
            TextEncoding::Windows1252 => "Windows-1252",
            TextEncoding::Koi8R => "KOI8-R",
            TextEncoding::Ibm866 => "IBM866",
            TextEncoding::Gbk => "GBK",
            TextEncoding::Big5 => "Big5",
            TextEncoding::ShiftJis => "Shift_JIS",
            TextEncoding::EucKr => "EUC-KR",
        }
    }

    /// Descriptive name for menus.
    pub fn menu_label(self) -> &'static str {
        match self {
            TextEncoding::Utf8 => "UTF-8",
            TextEncoding::Utf8Bom => tr("encoding.utf_8_with_bom"),
            TextEncoding::Utf16Le => "UTF-16 LE",
            TextEncoding::Utf16Be => "UTF-16 BE",
            TextEncoding::Windows1251 => tr("encoding.windows_1251_cyrillic"),
            TextEncoding::Windows1252 => tr("encoding.windows_1252_western_europe"),
            TextEncoding::Koi8R => tr("encoding.koi8_r_cyrillic"),
            TextEncoding::Ibm866 => tr("encoding.ibm866_dos_cyrillic"),
            TextEncoding::Gbk => tr("encoding.gbk_chinese"),
            TextEncoding::Big5 => tr("encoding.big5_chinese"),
            TextEncoding::ShiftJis => tr("encoding.shift_jis_japanese"),
            TextEncoding::EucKr => tr("encoding.euc_kr_korean"),
        }
    }

    /// The `encoding_rs` codec for single- and multi-byte legacy encodings.
    fn codec(self) -> Option<&'static Encoding> {
        match self {
            TextEncoding::Utf8 | TextEncoding::Utf8Bom => Some(encoding_rs::UTF_8),
            TextEncoding::Utf16Le | TextEncoding::Utf16Be => None,
            TextEncoding::Windows1251 => Some(encoding_rs::WINDOWS_1251),
            TextEncoding::Windows1252 => Some(encoding_rs::WINDOWS_1252),
            TextEncoding::Koi8R => Some(encoding_rs::KOI8_R),
            TextEncoding::Ibm866 => Some(encoding_rs::IBM866),
            TextEncoding::Gbk => Some(encoding_rs::GBK),
            TextEncoding::Big5 => Some(encoding_rs::BIG5),
            TextEncoding::ShiftJis => Some(encoding_rs::SHIFT_JIS),
            TextEncoding::EucKr => Some(encoding_rs::EUC_KR),
        }
    }

    fn from_codec(codec: &'static Encoding) -> TextEncoding {
        if codec == encoding_rs::UTF_8 {
            TextEncoding::Utf8
        } else if codec == encoding_rs::WINDOWS_1251 {
            TextEncoding::Windows1251
        } else if codec == encoding_rs::KOI8_R {
            TextEncoding::Koi8R
        } else if codec == encoding_rs::IBM866 {
            TextEncoding::Ibm866
        } else if codec == encoding_rs::GBK {
            TextEncoding::Gbk
        } else if codec == encoding_rs::BIG5 {
            TextEncoding::Big5
        } else if codec == encoding_rs::SHIFT_JIS {
            TextEncoding::ShiftJis
        } else if codec == encoding_rs::EUC_KR {
            TextEncoding::EucKr
        } else {
            TextEncoding::Windows1252
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LineEnding {
    Lf,
    CrLf,
    Cr,
}

impl LineEnding {
    pub const ALL: [LineEnding; 3] = [LineEnding::CrLf, LineEnding::Lf, LineEnding::Cr];

    /// The native ending for new documents.
    pub fn platform_default() -> LineEnding {
        if cfg!(windows) {
            LineEnding::CrLf
        } else {
            LineEnding::Lf
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LineEnding::Lf => "LF",
            LineEnding::CrLf => "CRLF",
            LineEnding::Cr => "CR",
        }
    }

    pub fn menu_label(self) -> &'static str {
        match self {
            LineEnding::Lf => "LF (Unix, macOS)",
            LineEnding::CrLf => "CRLF (Windows)",
            LineEnding::Cr => tr("encoding.cr_classic_mac"),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
            LineEnding::Cr => "\r",
        }
    }
}

/// Text decoded from bytes, with line endings normalized to `\n`.
#[derive(Debug)]
pub struct Decoded {
    pub text: String,
    pub encoding: TextEncoding,
    pub line_ending: LineEnding,
}

#[derive(Debug, PartialEq, Eq)]
pub enum DecodeError {
    /// The bytes look like a binary file rather than text.
    Binary,
}

#[derive(Debug, PartialEq, Eq)]
pub struct EncodeError {
    pub encoding: TextEncoding,
}

/// Guess the encoding of `bytes` and decode them.
pub fn detect_and_decode(bytes: Vec<u8>) -> Result<Decoded, DecodeError> {
    let encoding = if bytes.starts_with(&BOM_UTF8) {
        TextEncoding::Utf8Bom
    } else if bytes.starts_with(&BOM_UTF16_LE) {
        TextEncoding::Utf16Le
    } else if bytes.starts_with(&BOM_UTF16_BE) {
        TextEncoding::Utf16Be
    } else {
        let sniff = &bytes[..bytes.len().min(BINARY_SNIFF_LEN)];
        if sniff.contains(&0) {
            return Err(DecodeError::Binary);
        }
        return match String::from_utf8(bytes) {
            Ok(text) => Ok(finish_decode(text, TextEncoding::Utf8)),
            Err(error) => {
                let bytes = error.into_bytes();
                let encoding = guess_legacy(&bytes);
                Ok(decode_with(bytes, encoding))
            }
        };
    };
    Ok(decode_with(bytes, encoding))
}

fn guess_legacy(bytes: &[u8]) -> TextEncoding {
    let sample = &bytes[..bytes.len().min(DETECT_SAMPLE_LEN)];
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(sample, sample.len() == bytes.len());
    TextEncoding::from_codec(detector.guess(None, Utf8Detection::Allow))
}

/// Decode `bytes` as `encoding`. Invalid sequences become U+FFFD.
pub fn decode_with(mut bytes: Vec<u8>, encoding: TextEncoding) -> Decoded {
    if matches!(encoding, TextEncoding::Utf8 | TextEncoding::Utf8Bom) {
        if bytes.starts_with(&BOM_UTF8) {
            drop(bytes.drain(..BOM_UTF8.len()));
        }
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
        };
        return finish_decode(text, encoding);
    }

    let body = strip_bom(&bytes, encoding);
    let raw: Cow<'_, str> = match encoding {
        TextEncoding::Utf16Le => encoding_rs::UTF_16LE.decode_without_bom_handling(body).0,
        TextEncoding::Utf16Be => encoding_rs::UTF_16BE.decode_without_bom_handling(body).0,
        other => {
            other
                .codec()
                .expect("non UTF-16 encodings have a codec")
                .decode_without_bom_handling(body)
                .0
        }
    };
    let text = raw.into_owned();
    drop(bytes);
    finish_decode(text, encoding)
}

fn finish_decode(text: String, encoding: TextEncoding) -> Decoded {
    let line_ending = detect_line_ending(&text);
    Decoded {
        text: normalize_to_lf(text),
        encoding,
        line_ending,
    }
}

fn strip_bom(bytes: &[u8], encoding: TextEncoding) -> &[u8] {
    let bom: &[u8] = match encoding {
        TextEncoding::Utf16Le => &BOM_UTF16_LE,
        TextEncoding::Utf16Be => &BOM_UTF16_BE,
        _ => return bytes,
    };
    bytes.strip_prefix(bom).unwrap_or(bytes)
}

/// Encode `text` (already using the document's line endings) as `encoding`.
///
/// Fails instead of silently substituting characters the encoding cannot represent.
pub fn encode(text: &str, encoding: TextEncoding) -> Result<Vec<u8>, EncodeError> {
    match encoding {
        TextEncoding::Utf8 => Ok(text.as_bytes().to_vec()),
        TextEncoding::Utf8Bom => {
            let mut bytes = Vec::with_capacity(BOM_UTF8.len() + text.len());
            bytes.extend_from_slice(&BOM_UTF8);
            bytes.extend_from_slice(text.as_bytes());
            Ok(bytes)
        }
        TextEncoding::Utf16Le | TextEncoding::Utf16Be => {
            let little = encoding == TextEncoding::Utf16Le;
            let mut bytes = Vec::with_capacity(2 + text.len() * 2);
            bytes.extend_from_slice(if little { &BOM_UTF16_LE } else { &BOM_UTF16_BE });
            for unit in text.encode_utf16() {
                let pair = if little {
                    unit.to_le_bytes()
                } else {
                    unit.to_be_bytes()
                };
                bytes.extend_from_slice(&pair);
            }
            Ok(bytes)
        }
        other => {
            let codec = other.codec().expect("legacy encodings have a codec");
            let (bytes, _, had_errors) = codec.encode(text);
            if had_errors {
                Err(EncodeError { encoding })
            } else {
                Ok(bytes.into_owned())
            }
        }
    }
}

/// The dominant line ending; ties (including a text without line breaks) prefer the platform default.
fn detect_line_ending(text: &str) -> LineEnding {
    let (mut crlf, mut lf, mut cr) = (0usize, 0usize, 0usize);
    let mut bytes = text.bytes().peekable();
    while let Some(byte) = bytes.next() {
        match byte {
            b'\r' => {
                if bytes.peek() == Some(&b'\n') {
                    bytes.next();
                    crlf += 1;
                } else {
                    cr += 1;
                }
            }
            b'\n' => lf += 1,
            _ => {}
        }
    }
    let preferred = LineEnding::platform_default();
    let count = |ending: LineEnding| match ending {
        LineEnding::CrLf => crlf,
        LineEnding::Lf => lf,
        LineEnding::Cr => cr,
    };
    let max = crlf.max(lf).max(cr);
    if count(preferred) == max {
        preferred
    } else {
        [LineEnding::CrLf, LineEnding::Lf, LineEnding::Cr]
            .into_iter()
            .find(|ending| count(*ending) == max)
            .unwrap_or(preferred)
    }
}

/// Compact CRLF and convert lone CR without allocating another text buffer.
fn normalize_to_lf(text: String) -> String {
    let Some(first_cr) = text.find('\r') else {
        return text;
    };
    let mut bytes = text.into_bytes();
    let (mut read, mut write) = (first_cr, first_cr);
    while read < bytes.len() {
        let byte = bytes[read];
        read += 1;
        if byte == b'\r' && bytes.get(read) == Some(&b'\n') {
            continue;
        }
        bytes[write] = if byte == b'\r' { b'\n' } else { byte };
        write += 1;
    }
    bytes.truncate(write);
    String::from_utf8(bytes).expect("changing ASCII line endings preserves UTF-8")
}

/// Convert an `\n`-normalized text to the given line ending.
pub fn apply_line_ending(text: &str, ending: LineEnding) -> Cow<'_, str> {
    if ending == LineEnding::Lf || !text.contains('\n') {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.replace('\n', ending.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_round_trip() {
        let bytes = b"Hello\nworld".to_vec();
        let buffer = bytes.as_ptr();
        let decoded = detect_and_decode(bytes).unwrap();
        assert_eq!(decoded.text.as_ptr(), buffer);
        assert_eq!(decoded.encoding, TextEncoding::Utf8);
        assert_eq!(decoded.text, "Hello\nworld");
        assert_eq!(
            encode(&decoded.text, decoded.encoding).unwrap(),
            "Hello\nworld".as_bytes()
        );
    }

    #[test]
    fn utf8_bom_is_detected_and_stripped() {
        let mut bytes = BOM_UTF8.to_vec();
        bytes.extend_from_slice(b"abc");
        let buffer = bytes.as_ptr();
        let decoded = detect_and_decode(bytes).unwrap();
        assert_eq!(decoded.text.as_ptr(), buffer);
        assert_eq!(decoded.encoding, TextEncoding::Utf8Bom);
        assert_eq!(decoded.text, "abc");
        assert_eq!(
            encode("abc", TextEncoding::Utf8Bom).unwrap(),
            b"\xef\xbb\xbfabc"
        );
    }

    #[test]
    fn utf16_round_trip_both_orders() {
        for encoding in [TextEncoding::Utf16Le, TextEncoding::Utf16Be] {
            let bytes = encode("Hello, 世界 😀", encoding).unwrap();
            let decoded = detect_and_decode(bytes).unwrap();
            assert_eq!(decoded.encoding, encoding);
            assert_eq!(decoded.text, "Hello, 世界 😀");
        }
    }

    #[test]
    fn windows_1251_is_guessed_for_cyrillic() {
        let text = "Это обычный русский текст, сохранённый в старой кодировке. Съешь ещё этих мягких французских булок.";
        let (bytes, _, _) = encoding_rs::WINDOWS_1251.encode(text);
        let decoded = detect_and_decode(bytes.into_owned()).unwrap();
        assert_eq!(decoded.encoding, TextEncoding::Windows1251);
        assert_eq!(decoded.text, text);
    }

    #[test]
    fn legacy_encode_round_trip() {
        for encoding in [
            TextEncoding::Windows1251,
            TextEncoding::Koi8R,
            TextEncoding::Ibm866,
        ] {
            let bytes = encode("Hello", encoding).unwrap();
            assert_eq!(decode_with(bytes, encoding).text, "Hello");
        }
    }

    #[test]
    fn unrepresentable_characters_fail_to_encode() {
        assert_eq!(
            encode("emoji 😀", TextEncoding::Windows1251),
            Err(EncodeError {
                encoding: TextEncoding::Windows1251
            })
        );
    }

    #[test]
    fn nul_bytes_mean_binary() {
        assert_eq!(
            detect_and_decode(vec![0x89, b'P', b'N', b'G', 0, 1, 2]).unwrap_err(),
            DecodeError::Binary
        );
    }

    #[test]
    fn empty_input_is_empty_utf8() {
        let decoded = detect_and_decode(Vec::new()).unwrap();
        assert_eq!(decoded.text, "");
        assert_eq!(decoded.encoding, TextEncoding::Utf8);
    }

    #[test]
    fn line_endings_are_detected_and_normalized() {
        let bytes = "α\r\nβ\r\nc\n😀\r".as_bytes().to_vec();
        let buffer = bytes.as_ptr();
        let decoded = detect_and_decode(bytes).unwrap();
        assert_eq!(decoded.text.as_ptr(), buffer);
        assert_eq!(decoded.line_ending, LineEnding::CrLf);
        assert_eq!(decoded.text, "α\nβ\nc\n😀\n");
        assert_eq!(detect_line_ending("a\nb\n"), LineEnding::Lf);
        assert_eq!(detect_line_ending("a\rb\r"), LineEnding::Cr);
        assert_eq!(
            detect_line_ending("no breaks"),
            LineEnding::platform_default()
        );
    }

    #[test]
    fn line_ending_round_trip() {
        for ending in LineEnding::ALL {
            let converted = apply_line_ending("a\nb\n", ending).into_owned();
            let decoded = decode_with(converted.into_bytes(), TextEncoding::Utf8);
            assert_eq!(decoded.text, "a\nb\n");
            assert_eq!(decoded.line_ending, ending);
        }
    }

    #[test]
    fn explicit_utf8_replaces_invalid_sequences_after_stripping_bom() {
        let bytes = b"\xef\xbb\xbf\xff\r\n";
        let decoded = decode_with(bytes.to_vec(), TextEncoding::Utf8);
        assert_eq!(decoded.encoding, TextEncoding::Utf8);
        assert_eq!(decoded.line_ending, LineEnding::CrLf);
        assert_eq!(decoded.text, "\u{fffd}\n");
    }
}
