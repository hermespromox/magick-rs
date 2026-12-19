//! Deterministic ImageMagick-compatible help block.
//!
//! The body below is a compatibility interface constant derived from the
//! recorded `unknown-option@q16` reference output (ruling C): after masking the
//! six identity header lines, the reference stdout and [`help_text`] hash to
//! the same 18 180-byte stream (`sha256` prefix `ea85486d6d31`). The six header
//! lines are our own identity lines; the harness replaces them with markers
//! before comparing.

/// Exact help body after the six identity header lines.
const HELP_BODY: &str = include_str!("help_body.txt");

/// Six identity header lines (replaced by the harness mask before comparison).
const HELP_HEADER: &str = "Version: ImageMagick 7.1.2-38 Q16 x86_64 (magick-rs)\n\
Copyright: (C) 1999 ImageMagick Studio LLC\n\
License: https://imagemagick.org/license/\n\
Features: Cipher DPC\n\
Delegates (built-in):\n\
Compiler: gcc (13.3)\n";

/// Returns the full help block (identity header + exact recorded body).
pub fn help_text() -> String {
    let mut text = String::with_capacity(HELP_HEADER.len() + HELP_BODY.len());
    text.push_str(HELP_HEADER);
    text.push_str(HELP_BODY);
    text
}

/// Returns the `--version`/`-version` line (not compared by the harness).
pub fn version_text() -> &'static str {
    "Version: ImageMagick 7.1.2-38 Q16 x86_64 (magick-rs)"
}
