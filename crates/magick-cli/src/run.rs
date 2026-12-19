//! End-to-end CLI pipeline: conversion and `identify` (plan Task 12, spec §7).
//!
//! Flow: parse args → read input bytes → decode → apply operations in CLI
//! order → encode in memory → write the output once. On any error nothing is
//! written to stdout (except the help block on unknown option) and no partial
//! output file remains.

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;

use magick_coders::{CoderError, DecodeOptions, EncodeOptions};
use magick_core::{Image, Sequence};
use magick_ops::{colorspace, depth, resize, set_quality, strip};

use crate::args::{
    parse_args, CliError, Command, ConvertInvocation, IdentifyInvocation, Operation,
};
use crate::compat;
use crate::help::{help_text, version_text};
use crate::identify::{expand_format, identify_fields};

/// Internal pipeline failure: the message is a complete `magick: …` line
/// without the trailing newline.
struct Failure(String);

impl From<CliError> for Failure {
    fn from(error: CliError) -> Self {
        Self(error.to_string())
    }
}

fn emit_failure(message: &str) -> i32 {
    eprintln!("{message}");
    1
}

/// Entry point shared by the `magick` and `magick-rs` binaries.
pub fn run() -> i32 {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    run_with_args(&args)
}

/// Runs the CLI with `args` (argv excluding argv[0]) and returns the exit code.
pub fn run_with_args(args: &[OsString]) -> i32 {
    let command = match parse_args(args) {
        Ok(command) => command,
        Err(CliError::InvalidOption(opt)) => {
            let message = compat::invalid_argument_option(&opt);
            print_stdout(&help_text());
            return emit_failure(&message);
        }
        Err(error) => return emit_failure(&error.to_string()),
    };

    match command {
        Command::Help => {
            if print_stdout(&help_text()) {
                0
            } else {
                1
            }
        }
        Command::Version => {
            if print_stdout(&format!("{}\n", version_text())) {
                0
            } else {
                1
            }
        }
        Command::Convert(invocation) => match convert(&invocation) {
            Ok(()) => 0,
            Err(Failure(message)) => emit_failure(&message),
        },
        Command::Identify(invocation) => match identify(&invocation) {
            Ok(output) => {
                if print_stdout(&output) {
                    0
                } else {
                    1
                }
            }
            Err(Failure(message)) => emit_failure(&message),
        },
    }
}

fn print_stdout(text: &str) -> bool {
    let mut stdout = std::io::stdout().lock();
    stdout.write_all(text.as_bytes()).is_ok() && stdout.flush().is_ok()
}

fn input_display(input: &OsString) -> String {
    input.to_string_lossy().into_owned()
}

/// Reads the input file; maps `NotFound` to the verbatim `missing-input`
/// message with the path exactly as received in argv.
fn read_input(input: &OsString) -> Result<Vec<u8>, Failure> {
    let path = input_display(input);
    match std::fs::read(Path::new(input)) {
        Ok(bytes) => Ok(bytes),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(Failure(compat::unable_open_image(&path)))
        }
        Err(error) => Err(Failure(compat::io_failure(&path, &error.to_string()))),
    }
}

fn map_decode_error(path: &str, error: &CoderError) -> Failure {
    match error {
        CoderError::UnknownFormat { .. } => Failure(compat::no_decode_delegate(path)),
        CoderError::Truncated { format: "PNG" } => Failure(compat::insufficient_image_data(path)),
        other => Failure(compat::decode_failure(path, &other.to_string())),
    }
}

fn decode_input(input: &OsString) -> Result<(Vec<u8>, Sequence), Failure> {
    let path = input_display(input);
    let bytes = read_input(input)?;
    let sequence = magick_coders::decode(&bytes, Some(&path), &DecodeOptions::default())
        .map_err(|error| map_decode_error(&path, &error))?;
    Ok((bytes, sequence))
}

/// Decodes one image; Phase 2 supports single-frame inputs only.
fn decode_single_image(input: &OsString) -> Result<(Vec<u8>, Image), Failure> {
    let (bytes, sequence) = decode_input(input)?;
    let mut frames = sequence.into_frames();
    if frames.len() != 1 {
        return Err(Failure(compat::unsupported_sequence()));
    }
    let image = frames.pop().expect("length checked above");
    Ok((bytes, image))
}

fn convert(invocation: &ConvertInvocation) -> Result<(), Failure> {
    let (_bytes, mut image) = decode_single_image(&invocation.input)?;
    let mut quality_set = false;

    for operation in &invocation.operations {
        match operation {
            Operation::Resize(geometry) => {
                image = resize(&image, *geometry)
                    .map_err(|error| Failure(compat::operation_failure(&error.to_string())))?;
            }
            Operation::Colorspace(target) => {
                image = colorspace(&image, *target)
                    .map_err(|error| Failure(compat::operation_failure(&error.to_string())))?;
            }
            Operation::Depth(target) => {
                image = depth(&image, *target)
                    .map_err(|error| Failure(compat::operation_failure(&error.to_string())))?;
            }
            Operation::Quality(quality) => {
                image = set_quality(&image, *quality)
                    .map_err(|error| Failure(compat::operation_failure(&error.to_string())))?;
                quality_set = true;
            }
            Operation::Strip => {
                image = strip(&image);
            }
        }
    }

    let output = invocation.output.to_string_lossy().into_owned();
    let format =
        output_format(&output).ok_or_else(|| Failure(compat::unable_write_image(&output)))?;
    let options = EncodeOptions {
        quality: quality_set.then_some(image.header().quality),
        strip: false,
        progressive: false,
    };
    let encoded = magick_coders::encode(&image, format, &options).map_err(|error| match error {
        CoderError::UnsupportedFormat { .. } => Failure(compat::unable_write_image(&output)),
        other => Failure(compat::encode_failure(&output, &other.to_string())),
    })?;

    if let Err(error) = std::fs::write(Path::new(&invocation.output), &encoded) {
        // Single write call: remove any partial file left behind.
        let _ = std::fs::remove_file(Path::new(&invocation.output));
        return Err(Failure(compat::write_failure(&output, &error.to_string())));
    }
    Ok(())
}

/// Maps a lowercase output extension to the codec format name.
fn output_format(output: &str) -> Option<&'static str> {
    let file_part = output.rsplit('/').next().unwrap_or(output);
    let (_, extension) = file_part.rsplit_once('.')?;
    match extension.to_ascii_lowercase().as_str() {
        "png" => Some("png"),
        "ppm" | "pnm" => Some("ppm"),
        "jpg" | "jpeg" => Some("jpeg"),
        _ => None,
    }
}

fn identify(invocation: &IdentifyInvocation) -> Result<String, Failure> {
    let mut output = String::new();
    for input in &invocation.inputs {
        let path = input_display(input);
        let (bytes, image) = decode_single_image(input)?;
        let fields = identify_fields(&image, &bytes, &path);
        let expanded = expand_format(&invocation.format, &fields)
            .map_err(|spec| Failure(compat::unknown_format_specifier(&spec)))?;
        output.push_str(&expanded);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn output_format_extensions_are_case_insensitive() {
        assert_eq!(output_format("out.png"), Some("png"));
        assert_eq!(output_format("dir/out.PNG"), Some("png"));
        assert_eq!(output_format("out.ppm"), Some("ppm"));
        assert_eq!(output_format("out.pnm"), Some("ppm"));
        assert_eq!(output_format("out.jpg"), Some("jpeg"));
        assert_eq!(output_format("out.JPEG"), Some("jpeg"));
        assert_eq!(output_format("out.xyz"), None);
        assert_eq!(output_format("out"), None);
    }

    #[test]
    fn help_and_version_exit_zero() {
        assert_eq!(run_with_args(&os(&["--help"])), 0);
        assert_eq!(run_with_args(&os(&["--version"])), 0);
    }

    #[test]
    fn unknown_option_exits_one() {
        assert_eq!(run_with_args(&os(&["-bogus"])), 1);
    }

    #[test]
    fn missing_input_exits_one() {
        assert_eq!(
            run_with_args(&os(&["definitely-missing-t12.png", "out.png"])),
            1
        );
    }

    #[test]
    fn missing_option_value_exits_one() {
        assert_eq!(run_with_args(&os(&["-resize"])), 1);
    }

    #[test]
    fn identify_without_format_exits_one() {
        assert_eq!(
            run_with_args(&os(&["identify", "definitely-missing-t12.png"])),
            1
        );
    }
}
