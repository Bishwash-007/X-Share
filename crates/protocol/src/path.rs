//! Relative-path safety rules for manifest entries (`docs/PROTOCOL.md` §10.6,
//! `docs/SECURITY.md` §5).
//!
//! Paths are validated as portable, normalized relative paths so that a path
//! accepted on one platform is safe to materialize on every platform. This is
//! a wire-level check; `xshare-storage` additionally enforces destination
//! containment, symlink, and overwrite policy when writing.

use unicode_normalization::is_nfc;

use crate::limits::{MAX_PATH_SEGMENT_BYTES, MAX_PATH_SEGMENTS, MAX_RELATIVE_PATH_BYTES};

/// Which relative-path rule was violated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PathError {
    /// Path is empty.
    #[error("path is empty")]
    Empty,
    /// Path starts with `/` (absolute).
    #[error("path is absolute")]
    Absolute,
    /// Path contains a backslash; `/` is the only separator.
    #[error("path contains a backslash")]
    Backslash,
    /// Path contains an empty segment (`//` or trailing `/`).
    #[error("path contains an empty segment")]
    EmptySegment,
    /// Path contains a `.` or `..` segment.
    #[error("path contains a dot segment")]
    DotSegment,
    /// Path exceeds the byte-length limit.
    #[error("path is too long")]
    TooLong,
    /// A segment exceeds the byte-length limit.
    #[error("path segment is too long")]
    SegmentTooLong,
    /// Path has too many segments.
    #[error("path is too deep")]
    TooDeep,
    /// Path contains a control character.
    #[error("path contains a control character")]
    ControlCharacter,
    /// Path contains a bidirectional-override/isolate character (spoofing risk).
    #[error("path contains a bidirectional control character")]
    BidiControl,
    /// Path contains a character reserved on Windows (`< > : " | ? *`).
    #[error("path contains a reserved character")]
    ReservedCharacter,
    /// A segment is a reserved Windows device name (e.g. `CON`, `nul.txt`).
    #[error("path contains a reserved device name")]
    ReservedName,
    /// A segment ends with `.` or a space.
    #[error("path segment ends with a dot or space")]
    TrailingDotOrSpace,
    /// Path is not in Unicode Normalization Form C.
    #[error("path is not NFC-normalized")]
    NotNfc,
}

const RESERVED_CHARS: [char; 7] = ['<', '>', ':', '"', '|', '?', '*'];

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn is_reserved_device_name(segment: &str) -> bool {
    // Windows treats `NAME.ext` and `NAME ` like the bare device name.
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .trim_end_matches(' ');
    let upper = stem.to_uppercase();
    if matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) {
        return true;
    }
    let mut chars = upper.chars();
    let prefix: String = chars.by_ref().take(3).collect();
    let rest: Vec<char> = chars.collect();
    (prefix == "COM" || prefix == "LPT")
        && rest.len() == 1
        && matches!(rest[0], '0'..='9' | '\u{00B9}' | '\u{00B2}' | '\u{00B3}')
}

/// Validates a manifest relative path. See module docs for the rule set.
pub fn validate_relative_path(path: &str) -> Result<(), PathError> {
    if path.is_empty() {
        return Err(PathError::Empty);
    }
    if path.len() > MAX_RELATIVE_PATH_BYTES {
        return Err(PathError::TooLong);
    }
    if path.starts_with('/') {
        return Err(PathError::Absolute);
    }
    for c in path.chars() {
        if c == '\\' {
            return Err(PathError::Backslash);
        }
        if c.is_control() {
            return Err(PathError::ControlCharacter);
        }
        if is_bidi_control(c) {
            return Err(PathError::BidiControl);
        }
        if RESERVED_CHARS.contains(&c) {
            return Err(PathError::ReservedCharacter);
        }
    }
    if !is_nfc(path) {
        return Err(PathError::NotNfc);
    }
    let mut count = 0usize;
    for segment in path.split('/') {
        count += 1;
        if count > MAX_PATH_SEGMENTS {
            return Err(PathError::TooDeep);
        }
        match segment {
            "" => return Err(PathError::EmptySegment),
            "." | ".." => return Err(PathError::DotSegment),
            _ => {}
        }
        if segment.len() > MAX_PATH_SEGMENT_BYTES {
            return Err(PathError::SegmentTooLong);
        }
        if segment.ends_with('.') || segment.ends_with(' ') {
            return Err(PathError::TrailingDotOrSpace);
        }
        if is_reserved_device_name(segment) {
            return Err(PathError::ReservedName);
        }
    }
    Ok(())
}

/// Case-insensitive collision key: two manifest paths with equal keys would
/// collide on case-insensitive filesystems (macOS, Windows defaults).
pub(crate) fn collision_key(path: &str) -> String {
    path.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_ordinary_paths() {
        for ok in [
            "photo.jpg",
            "folder/photo.jpg",
            "a/b/c/d.txt",
            ".hidden",
            "…weird ünïcode 名前.txt",
            "console.log",
            "COM10",
            "nul-terminated.txt",
        ] {
            assert_eq!(validate_relative_path(ok), Ok(()), "{ok}");
        }
    }

    #[test]
    fn rejects_unsafe_paths() {
        let long_segment = "a".repeat(MAX_PATH_SEGMENT_BYTES + 1);
        let deep = vec!["d"; MAX_PATH_SEGMENTS + 1].join("/");
        let cases: Vec<(&str, PathError)> = vec![
            ("", PathError::Empty),
            ("/etc/passwd", PathError::Absolute),
            ("..\\x", PathError::Backslash),
            ("a//b", PathError::EmptySegment),
            ("a/", PathError::EmptySegment),
            ("../x", PathError::DotSegment),
            ("a/../../x", PathError::DotSegment),
            ("./x", PathError::DotSegment),
            ("a\u{0}b", PathError::ControlCharacter),
            ("a\nb", PathError::ControlCharacter),
            ("gpj\u{202E}exe.jpg", PathError::BidiControl),
            ("C:/x", PathError::ReservedCharacter),
            ("a?b", PathError::ReservedCharacter),
            ("CON", PathError::ReservedName),
            ("dir/nul.txt", PathError::ReservedName),
            ("com1", PathError::ReservedName),
            ("LPT\u{00B9}.txt", PathError::ReservedName),
            ("name.", PathError::TrailingDotOrSpace),
            ("name ", PathError::TrailingDotOrSpace),
            ("e\u{0301}.txt", PathError::NotNfc),
            (long_segment.as_str(), PathError::SegmentTooLong),
            (deep.as_str(), PathError::TooDeep),
        ];
        for (path, expected) in cases {
            assert_eq!(validate_relative_path(path), Err(expected), "{path:?}");
        }
        let too_long = "a/".repeat(MAX_RELATIVE_PATH_BYTES / 2) + "a";
        assert_eq!(validate_relative_path(&too_long), Err(PathError::TooLong));
    }
}
