//! Turns the end of FFmpeg's log into an error a person can act on.

use xnz_core::{Error, ErrorCode};

/// The first match wins, so causes come before the generic consequences FFmpeg prints after them.
const PATTERNS: &[(&str, ErrorCode)] = &[
    ("not on whitelist", ErrorCode::Unsupported),
    ("No space left on device", ErrorCode::DiskFull),
    ("Permission denied", ErrorCode::PermissionDenied),
    ("Cannot allocate memory", ErrorCode::TooLarge),
    ("moov atom not found", ErrorCode::Corrupt),
    ("Unknown encoder", ErrorCode::Unsupported),
    ("Unknown decoder", ErrorCode::Unsupported),
    ("Decoder not found", ErrorCode::Unsupported),
    ("no decoder found", ErrorCode::Unsupported),
    ("Decoding requested, but no decoder", ErrorCode::Unsupported),
    ("encryption info", ErrorCode::Unsupported),
    ("not currently supported in container", ErrorCode::Unsupported),
    ("codec not supported in", ErrorCode::Unsupported),
    ("Not yet implemented in FFmpeg", ErrorCode::Unsupported),
    ("Invalid data found when processing input", ErrorCode::Corrupt),
    ("could not find codec parameters", ErrorCode::Corrupt),
    ("does not contain any stream", ErrorCode::Corrupt),
    ("End of file", ErrorCode::Corrupt),
    ("No such file or directory", ErrorCode::NotFound),
];

pub fn classify(log: &str) -> Error {
    let code = PATTERNS.iter().find(|(text, _)| log.contains(text)).map_or(ErrorCode::Internal, |(_, code)| *code);
    let lines: Vec<&str> = log.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let detail = lines[lines.len().saturating_sub(4)..].join("\n");
    let detail = match code {
        ErrorCode::Unsupported if log.contains("not on whitelist") => format!("this is not a media file\n{detail}"),
        _ => detail,
    };
    Error::new(code, detail.chars().take(1500).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_cause_not_the_consequence() {
        let code = |log: &str| classify(log).code;
        assert_eq!(code("[mov] moov atom not found\nx.mp4: Invalid data found when processing input"), ErrorCode::Corrupt);
        assert_eq!(code("[concat] Format not on whitelist 'mov'\nx.mp4: Invalid argument"), ErrorCode::Unsupported);
        assert_eq!(code("av_interleaved_write_frame(): No space left on device"), ErrorCode::DiskFull);
        assert_eq!(code("something new"), ErrorCode::Internal);
    }
}
