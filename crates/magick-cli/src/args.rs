//! Ordered ImageMagick-style argument parser (no clap, no filesystem access).
//!
//! Grammar (spec §7.2):
//!
//! ```text
//! magick [identify] <inputs…> <operations…> <outputs…>
//! magick identify -format <fmt> <inputs…>
//! ```
//!
//! First non-option token before any option is the input; the last
//! non-option token after at least one option is the output. With no options
//! at all, the first positional is the input and the second is the output.
//! Phase 2 supports a single input and a single output.

use std::ffi::OsString;
use std::fmt;
use std::str::FromStr;

use magick_core::{
    parse_colorspace, parse_depth, parse_quality, Colorspace, Depth, ResizeGeometry,
};

use crate::compat;

/// A single conversion operation, in the order it appeared on the command line.
#[derive(Debug, Clone, PartialEq)]
pub enum Operation {
    Resize(ResizeGeometry),
    Colorspace(Colorspace),
    Depth(Depth),
    Quality(u8),
    Strip,
}

/// Conversion invocation: one input, ordered operations, one output.
#[derive(Debug, Clone, PartialEq)]
pub struct ConvertInvocation {
    pub input: OsString,
    pub operations: Vec<Operation>,
    pub output: OsString,
}

/// `identify` invocation: explicit format and one or more inputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentifyInvocation {
    pub format: String,
    pub inputs: Vec<OsString>,
}

/// Parsed command.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Convert(ConvertInvocation),
    Identify(IdentifyInvocation),
    Help,
    Version,
}

/// CLI parsing error. The `Display` text is the verbatim/provisional stderr
/// line without the trailing newline (the emitter adds it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    /// Unknown option, as received (`"-bogus"`).
    InvalidOption(String),
    /// Option requires a value (`"-resize"`, `"-format"`).
    MissingOptionValue(String),
    MissingInput,
    MissingOutput,
    MultipleInputsUnsupported,
    InvalidResize(String),
    InvalidColorspace(String),
    InvalidDepth(String),
    InvalidQuality(String),
    UnknownSubcommand(String),
    /// Provisional I/O failure; `message` is a complete compat line.
    Io {
        message: String,
    },
    /// Provisional decode failure; `message` is a complete compat line.
    Decode {
        message: String,
    },
    /// Provisional encode failure; `message` is a complete compat line.
    Encode {
        message: String,
    },
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidOption(opt) => f.write_str(&compat::invalid_argument_option(opt)),
            Self::MissingOptionValue(opt) => f.write_str(&compat::missing_option_value(opt)),
            Self::MissingInput => f.write_str(compat::MISSING_INPUT),
            Self::MissingOutput => f.write_str(compat::MISSING_OUTPUT),
            Self::MultipleInputsUnsupported => f.write_str(compat::MULTIPLE_INPUTS_UNSUPPORTED),
            Self::InvalidResize(detail) => {
                f.write_str(&compat::invalid_option_value("-resize", detail))
            }
            Self::InvalidColorspace(detail) => {
                f.write_str(&compat::invalid_option_value("-colorspace", detail))
            }
            Self::InvalidDepth(detail) => {
                f.write_str(&compat::invalid_option_value("-depth", detail))
            }
            Self::InvalidQuality(detail) => {
                f.write_str(&compat::invalid_option_value("-quality", detail))
            }
            Self::UnknownSubcommand(name) => f.write_str(&compat::unknown_subcommand(name)),
            Self::Io { message } | Self::Decode { message } | Self::Encode { message } => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for CliError {}

/// Parses `args` (argv excluding argv[0]) without touching the filesystem.
pub fn parse_args(args: &[OsString]) -> Result<Command, CliError> {
    if let Some(first) = args.first() {
        if first == "identify" {
            return parse_identify(&args[1..]);
        }
        if let Some(text) = first.to_str() {
            match text {
                "-help" | "--help" => return Ok(Command::Help),
                "-version" | "--version" => return Ok(Command::Version),
                _ => {}
            }
        }
    }
    parse_convert(args)
}

fn parse_identify(args: &[OsString]) -> Result<Command, CliError> {
    let mut format: Option<String> = None;
    let mut inputs: Vec<OsString> = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let token = &args[index];
        let text = token.to_string_lossy();
        if text == "-format" {
            let Some(value) = args.get(index + 1) else {
                return Err(CliError::MissingOptionValue("-format".to_string()));
            };
            format = Some(value.to_string_lossy().into_owned());
            index += 2;
        } else if text.starts_with('-') && text.len() > 1 {
            return Err(CliError::InvalidOption(text.into_owned()));
        } else {
            inputs.push(token.clone());
            index += 1;
        }
    }
    let Some(format) = format else {
        // Phase 2 decision (frozen): `-format` is required for `identify`.
        return Err(CliError::MissingOptionValue("-format".to_string()));
    };
    if inputs.is_empty() {
        return Err(CliError::MissingInput);
    }
    Ok(Command::Identify(IdentifyInvocation { format, inputs }))
}

fn parse_convert(args: &[OsString]) -> Result<Command, CliError> {
    let mut pre_positionals: Vec<OsString> = Vec::new();
    let mut post_positionals: Vec<OsString> = Vec::new();
    let mut operations: Vec<Operation> = Vec::new();
    let mut seen_option = false;
    let mut index = 0;

    while index < args.len() {
        let token = &args[index];
        let text = token.to_string_lossy();
        if text.starts_with('-') && text.len() > 1 {
            seen_option = true;
            match text.as_ref() {
                "-help" | "--help" => return Ok(Command::Help),
                "-version" | "--version" => return Ok(Command::Version),
                "-strip" => {
                    operations.push(Operation::Strip);
                    index += 1;
                }
                "-resize" | "-colorspace" | "-depth" | "-quality" => {
                    let Some(value_token) = args.get(index + 1) else {
                        return Err(CliError::MissingOptionValue(text.into_owned()));
                    };
                    let value_text = value_token.to_string_lossy();
                    if value_text.starts_with('-') && value_text.len() > 1 {
                        return Err(CliError::MissingOptionValue(text.into_owned()));
                    }
                    let operation =
                        match text.as_ref() {
                            "-resize" => ResizeGeometry::from_str(&value_text)
                                .map(Operation::Resize)
                                .map_err(|error| CliError::InvalidResize(error.to_string()))?,
                            "-colorspace" => parse_colorspace(&value_text)
                                .map(Operation::Colorspace)
                                .map_err(|error| CliError::InvalidColorspace(error.to_string()))?,
                            "-depth" => parse_depth(&value_text)
                                .map(Operation::Depth)
                                .map_err(|error| CliError::InvalidDepth(error.to_string()))?,
                            "-quality" => parse_quality(&value_text)
                                .map(Operation::Quality)
                                .map_err(|error| CliError::InvalidQuality(error.to_string()))?,
                            _ => unreachable!("option matched above"),
                        };
                    operations.push(operation);
                    index += 2;
                }
                _ => return Err(CliError::InvalidOption(text.into_owned())),
            }
        } else if seen_option {
            post_positionals.push(token.clone());
            index += 1;
        } else {
            if pre_positionals.len() >= 2 {
                return Err(CliError::MultipleInputsUnsupported);
            }
            pre_positionals.push(token.clone());
            index += 1;
        }
    }

    if !post_positionals.is_empty() && pre_positionals.len() > 1 {
        return Err(CliError::MultipleInputsUnsupported);
    }
    let input = pre_positionals.first().cloned();
    let output = if let Some(last) = post_positionals.last() {
        Some(last.clone())
    } else {
        pre_positionals.get(1).cloned()
    };

    let Some(input) = input else {
        return Err(CliError::MissingInput);
    };
    let Some(output) = output else {
        return Err(CliError::MissingOutput);
    };
    Ok(Command::Convert(ConvertInvocation {
        input,
        operations,
        output,
    }))
}
