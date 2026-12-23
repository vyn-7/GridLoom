//! Small text helpers shared by adapters and report construction.
//!
//! Workbook-controlled strings are never passed through here except as data.
//! The helpers only bound length, strip control characters from parser error
//! text, and render paths with forward slashes for stable report output.

use std::path::{Component, Path};

/// Bound and strip control characters from dependency error text before it is
/// shown or stored. Parser errors can echo attribute values, so output is kept
/// short and single-line.
pub(crate) fn sanitize_reason(reason: &str) -> String {
    const MAX_CHARS: usize = 300;
    let cleaned: String = reason
        .chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .take(MAX_CHARS)
        .collect();
    if reason.chars().count() > MAX_CHARS {
        format!("{cleaned}…")
    } else {
        cleaned
    }
}

/// Render a relative path with `/` separators for report output.
///
/// Returns `(display, lossy)`. `lossy` is true when a path component was not
/// valid UTF-8 and had to be replaced. Callers must surface that as a coverage
/// gap instead of pretending the display string is an exact identity.
pub(crate) fn relative_path_string(path: &Path) -> (String, bool) {
    let mut parts: Vec<String> = Vec::new();
    let mut lossy = false;
    for component in path.components() {
        match component {
            Component::Normal(value) => match value.to_str() {
                Some(text) => parts.push(text.to_string()),
                None => {
                    lossy = true;
                    parts.push(value.to_string_lossy().into_owned());
                }
            },
            Component::CurDir => {}
            Component::ParentDir => parts.push("..".to_string()),
            Component::RootDir => {}
            Component::Prefix(prefix) => {
                lossy = true;
                parts.push(prefix.as_os_str().to_string_lossy().into_owned());
            }
        }
    }
    (parts.join("/"), lossy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_bounds_length_and_strips_controls() {
        let text = format!("line\none\u{0007}{}", "x".repeat(400));
        let cleaned = sanitize_reason(&text);
        assert!(!cleaned.contains('\n'));
        assert!(!cleaned.contains('\u{0007}'));
        assert!(cleaned.ends_with('…'));
        assert!(cleaned.chars().count() <= 301);
    }

    #[cfg(unix)]
    #[test]
    fn invalid_bytes_and_literal_replacement_characters_have_distinct_loss_flags() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        // Exercise invalid bytes even on filesystems that reject them at creation.
        let invalid = Path::new(OsStr::from_bytes(b"bad-\xff-name.xlsx"));
        let literal = "bad-\u{FFFD}-name.xlsx";
        assert_eq!(relative_path_string(invalid), (literal.to_owned(), true));
        assert_eq!(
            relative_path_string(Path::new(literal)),
            (literal.to_owned(), false)
        );
    }

    #[test]
    fn relative_paths_use_forward_slashes() {
        let (display, lossy) = relative_path_string(Path::new("folder/sub/file.xlsx"));
        assert_eq!(display, "folder/sub/file.xlsx");
        assert!(!lossy);
    }
}
