//! `magick-cli`: ordered ImageMagick-compatible parser, verbatim compatibility
//! messages, help block, and (Task 12) the conversion pipeline.

pub mod args;
pub mod compat;
pub mod help;

pub use args::{parse_args, CliError, Command, ConvertInvocation, IdentifyInvocation, Operation};
pub use compat::PREFIX;
pub use help::{help_text, version_text};

/// Entry point shared by the `magick` and `magick-rs` binaries.
/// The full pipeline is wired in Task 12.
pub fn run() -> i32 {
    110
}
