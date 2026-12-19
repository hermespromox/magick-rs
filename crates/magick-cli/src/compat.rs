//! Verbatim ImageMagick 7.1.2-38 compatibility messages.
//!
//! Ruling C: these strings are interface constants observed from the pinned
//! reference output; no ImageMagick source code is copied. Every message is
//! emitted by the CLI with a single trailing `\n` on stderr, stdout empty
//! (except `invalid_argument_option`, which also prints the help block on
//! stdout). The literal prefix is always `magick: `, regardless of the binary
//! name (`magick` or `magick-rs`).

/// Literal stderr prefix shared by both binaries.
pub const PREFIX: &str = "magick: ";

/// `missing-input` fixture message. The path is inserted verbatim as received
/// in argv (no canonicalisation, no basename extraction).
pub fn unable_open_image(path: &str) -> String {
    format!(
        "{PREFIX}unable to open image '{path}': No such file or directory @ error/blob.c/OpenBlob/3759."
    )
}

/// `unknown-option` fixture message (helped printed on stdout as well).
pub fn invalid_argument_option(opt: &str) -> String {
    format!(
        "{PREFIX}invalid argument for option {opt} @ error/magick-cli.c/MagickImageCommand/1420."
    )
}

/// `truncated-png` fixture message (backtick open, apostrophe close).
pub fn insufficient_image_data(path: &str) -> String {
    format!("{PREFIX}insufficient image data in file `{path}' @ error/png.c/ReadPNGImage/3998.")
}

/// `not-an-image` fixture message (backtick open, apostrophe close).
pub fn no_decode_delegate(path: &str) -> String {
    format!(
        "{PREFIX}no decode delegate for this image format `{path}' @ error/constitute.c/ReadImageInternal/776."
    )
}

// ---------------------------------------------------------------------------
// Provisional messages: not covered by recorded fixtures yet. They must be
// frozen by a real recording (Task 16); they exit 1 and print nothing on
// stdout. Do not treat them as reference-verified.
// ---------------------------------------------------------------------------

/// Provisional (to be frozen by recording): missing value for an option.
/// Uses the IM invalid-argument form recommended by the plan.
pub fn missing_option_value(opt: &str) -> String {
    invalid_argument_option(opt)
}

/// Provisional (to be frozen by recording): no input image given.
pub const MISSING_INPUT: &str =
    "magick: no input image specified @ error/magick-cli.c/MagickImageCommand/1420.";

/// Provisional (to be frozen by recording): no output image given.
pub const MISSING_OUTPUT: &str =
    "magick: no output image specified @ error/magick-cli.c/MagickImageCommand/1420.";

/// Provisional (to be frozen by recording): more than one input image.
pub const MULTIPLE_INPUTS_UNSUPPORTED: &str =
    "magick: multiple input images are not supported @ error/magick-cli.c/MagickImageCommand/1420.";

/// Provisional (to be frozen by recording): unknown subcommand.
pub fn unknown_subcommand(name: &str) -> String {
    format!("{PREFIX}unknown subcommand '{name}' @ error/magick-cli.c/MagickImageCommand/1420.")
}

/// Provisional (to be frozen by recording): invalid option value.
pub fn invalid_option_value(opt: &str, detail: &str) -> String {
    format!(
        "{PREFIX}invalid argument for option {opt}: {detail} @ error/magick-cli.c/MagickImageCommand/1420."
    )
}

/// Provisional (to be frozen by recording): unknown output format/extension.
pub fn unable_write_image(out: &str) -> String {
    format!("{PREFIX}unable to write image '{out}' @ error/constitute.c/WriteImage/1355.")
}

/// Provisional: generic input I/O failure (other than `NotFound`).
pub fn io_failure(path: &str, detail: &str) -> String {
    format!("{PREFIX}unable to open image '{path}': {detail} @ error/blob.c/OpenBlob/3759.")
}

/// Provisional: decode failure without a recorded verbatim counterpart.
pub fn decode_failure(path: &str, detail: &str) -> String {
    format!("{PREFIX}unable to decode image '{path}': {detail}")
}

/// Provisional: operation (`-resize`, `-colorspace`, `-depth`, `-quality`)
/// failed on the decoded image.
pub fn operation_failure(detail: &str) -> String {
    format!("{PREFIX}{detail}")
}

/// Provisional: encoder failure after the output extension was recognised.
pub fn encode_failure(out: &str, detail: &str) -> String {
    format!("{PREFIX}unable to encode image '{out}': {detail}")
}

/// Provisional: output write failure.
pub fn write_failure(out: &str, detail: &str) -> String {
    format!("{PREFIX}unable to write image '{out}': {detail}")
}

/// Provisional: multi-frame sequence passed to a single-output Phase 2 CLI.
pub fn unsupported_sequence() -> String {
    format!("{PREFIX}multi-frame images are not supported @ error/magick-cli.c/MagickImageCommand/1420.")
}

/// Provisional: unknown `%[...]` token in an `identify -format` string.
pub fn unknown_format_specifier(spec: &str) -> String {
    format!(
        "{PREFIX}unknown image format specifier '%[{spec}]' @ error/magick-cli.c/MagickImageCommand/1420."
    )
}
