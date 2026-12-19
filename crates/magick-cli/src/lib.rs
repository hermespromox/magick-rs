//! `magick-cli`: ordered ImageMagick-compatible parser, verbatim compatibility
//! messages, help block and the end-to-end conversion/identify pipeline.

pub mod args;
pub mod compat;
pub mod help;
pub mod identify;
pub mod run;

pub use args::{parse_args, CliError, Command, ConvertInvocation, IdentifyInvocation, Operation};
pub use compat::PREFIX;
pub use help::{help_text, version_text};
pub use identify::{expand_format, identify_fields, IdentifyFields};
pub use run::{run, run_with_args};
