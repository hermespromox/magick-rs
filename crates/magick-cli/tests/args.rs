//! Task 11 tests: ordered argv parser, exact compatibility messages and the
//! masked help block (no filesystem access, no pipeline).

use std::ffi::OsString;
use std::path::PathBuf;

use magick_cli::compat;
use magick_cli::{
    help_text, parse_args, version_text, CliError, Command, ConvertInvocation, IdentifyInvocation,
    Operation,
};
use magick_core::{Colorspace, Depth, ResizeGeometry};
use sha2::{Digest, Sha256};

fn os(args: &[&str]) -> Vec<OsString> {
    args.iter().map(OsString::from).collect()
}

/// Replicates `harness/src/compare.rs` identity-line masking: the six build
/// identity lines become stable markers (newline preserved).
fn mask_identity_lines(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut start = 0;
    loop {
        let end = match bytes[start..].iter().position(|&b| b == b'\n') {
            Some(position) => start + position,
            None => bytes.len(),
        };
        let line = &bytes[start..end];
        if line.starts_with(b"Version: ImageMagick ") {
            out.extend_from_slice(b"<version-line>");
        } else if line.starts_with(b"Copyright: ") {
            out.extend_from_slice(b"<copyright-line>");
        } else if line.starts_with(b"License: https://imagemagick.org") {
            out.extend_from_slice(b"<license-line>");
        } else if line.starts_with(b"Features: ") {
            out.extend_from_slice(b"<features-line>");
        } else if line.starts_with(b"Delegates ") || line.starts_with(b"Delegates:") {
            out.extend_from_slice(b"<delegates-line>");
        } else if line.starts_with(b"Compiler: ") {
            out.extend_from_slice(b"<compiler-line>");
        } else {
            out.extend_from_slice(line);
        }
        if end < bytes.len() {
            out.push(b'\n');
            start = end + 1;
        } else {
            break;
        }
    }
    out
}

fn manifest_path(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative)
}

#[test]
fn help_masked_matches_recorded_stream_exactly() {
    let masked = mask_identity_lines(help_text().as_bytes());
    let expected = std::fs::read(manifest_path("tests/data/help_masked.txt")).unwrap();
    assert_eq!(masked.len(), 18_180, "masked help length");
    assert_eq!(masked, expected, "masked help bytes");
    let digest = Sha256::digest(&masked);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    assert!(
        hex.starts_with("ea85486d6d31"),
        "sha256 prefix mismatch: {hex}"
    );

    // The stored expectation itself is derived from the recorded reference
    // stdout (read-only) with the same mask.
    let recorded = std::fs::read(manifest_path(
        "../../suites/errors/recorded/unknown-option@q16/stdout",
    ))
    .unwrap();
    assert_eq!(mask_identity_lines(&recorded), expected);
}

#[test]
fn help_raw_starts_with_six_identity_prefixes() {
    let text = help_text();
    let lines: Vec<&str> = text.lines().take(6).collect();
    assert_eq!(lines.len(), 6);
    assert!(
        lines[0].starts_with("Version: ImageMagick "),
        "{:?}",
        lines[0]
    );
    assert!(lines[1].starts_with("Copyright: "), "{:?}", lines[1]);
    assert!(
        lines[2].starts_with("License: https://imagemagick.org"),
        "{:?}",
        lines[2]
    );
    assert!(lines[3].starts_with("Features: "), "{:?}", lines[3]);
    assert!(
        lines[4].starts_with("Delegates ") || lines[4].starts_with("Delegates:"),
        "{:?}",
        lines[4]
    );
    assert!(lines[5].starts_with("Compiler: "), "{:?}", lines[5]);
    assert!(text.contains("Usage: magick"));
    assert_eq!(
        version_text(),
        "Version: ImageMagick 7.1.2-38 Q16 x86_64 (magick-rs)"
    );
}

#[test]
fn compat_messages_are_byte_exact() {
    assert_eq!(compat::PREFIX, "magick: ");
    assert_eq!(
        compat::unable_open_image("missing.png"),
        "magick: unable to open image 'missing.png': No such file or directory @ error/blob.c/OpenBlob/3759."
    );
    assert_eq!(
        compat::invalid_argument_option("-bogus"),
        "magick: invalid argument for option -bogus @ error/magick-cli.c/MagickImageCommand/1420."
    );
    assert_eq!(
        compat::insufficient_image_data("/work/image.png"),
        "magick: insufficient image data in file `/work/image.png' @ error/png.c/ReadPNGImage/3998."
    );
    assert_eq!(
        compat::no_decode_delegate("/work/image.bin"),
        "magick: no decode delegate for this image format `/work/image.bin' @ error/constitute.c/ReadImageInternal/776."
    );
    // Paths are inserted verbatim, no canonicalisation.
    assert_eq!(
        compat::unable_open_image("../a/./b c.png"),
        "magick: unable to open image '../a/./b c.png': No such file or directory @ error/blob.c/OpenBlob/3759."
    );
}

#[test]
fn compat_provisional_messages_are_prefixed_and_documented() {
    for message in [
        compat::missing_option_value("-resize"),
        compat::missing_option_value("-format"),
        compat::MISSING_INPUT.to_string(),
        compat::MISSING_OUTPUT.to_string(),
        compat::MULTIPLE_INPUTS_UNSUPPORTED.to_string(),
        compat::unknown_subcommand("frobnicate"),
        compat::invalid_option_value("-depth", "invalid depth 17"),
        compat::unable_write_image("out.xyz"),
    ] {
        assert!(message.starts_with(compat::PREFIX), "{message}");
        assert!(message.ends_with('.'), "{message}");
        assert!(!message.ends_with('\n'), "{message}");
    }
    assert_eq!(
        compat::unable_write_image("out.xyz"),
        "magick: unable to write image 'out.xyz' @ error/constitute.c/WriteImage/1355."
    );
}

#[test]
fn convert_resize_percent() {
    let cmd = parse_args(&os(&["img.png", "-resize", "50%", "out.png"])).unwrap();
    assert_eq!(
        cmd,
        Command::Convert(ConvertInvocation {
            input: OsString::from("img.png"),
            operations: vec![Operation::Resize(ResizeGeometry::Percent(50.0))],
            output: OsString::from("out.png"),
        })
    );
}

#[test]
fn convert_resize_box_and_operations_order_preserved() {
    let cmd = parse_args(&os(&[
        "img.jpg",
        "-resize",
        "64x64",
        "-colorspace",
        "Gray",
        "-depth",
        "8",
        "-quality",
        "80",
        "-strip",
        "out.png",
    ]))
    .unwrap();
    let Command::Convert(inv) = cmd else {
        panic!("expected convert");
    };
    assert_eq!(inv.input, OsString::from("img.jpg"));
    assert_eq!(inv.output, OsString::from("out.png"));
    assert_eq!(
        inv.operations,
        vec![
            Operation::Resize(ResizeGeometry::Box {
                width: Some(64),
                height: Some(64),
                mode: magick_core::BoxMode::Fit,
            }),
            Operation::Colorspace(Colorspace::Gray),
            Operation::Depth(Depth::new(8).unwrap()),
            Operation::Quality(80),
            Operation::Strip,
        ]
    );
}

#[test]
fn convert_all_resize_geometries_and_colorspaces() {
    for (geom, expected) in [
        (
            "64x64^",
            ResizeGeometry::Box {
                width: Some(64),
                height: Some(64),
                mode: magick_core::BoxMode::Fill,
            },
        ),
        (
            "64x64!",
            ResizeGeometry::Box {
                width: Some(64),
                height: Some(64),
                mode: magick_core::BoxMode::Force,
            },
        ),
        (
            "10x",
            ResizeGeometry::Box {
                width: Some(10),
                height: None,
                mode: magick_core::BoxMode::Fit,
            },
        ),
        (
            "x10",
            ResizeGeometry::Box {
                width: None,
                height: Some(10),
                mode: magick_core::BoxMode::Fit,
            },
        ),
    ] {
        let cmd = parse_args(&os(&["in.png", "-resize", geom, "out.png"])).unwrap();
        let Command::Convert(inv) = cmd else {
            panic!("expected convert")
        };
        assert_eq!(inv.operations, vec![Operation::Resize(expected)], "{geom}");
    }
    for (name, expected) in [
        ("gray", Colorspace::Gray),
        ("Grey", Colorspace::Gray),
        ("LinearGray", Colorspace::LinearGray),
        ("sRGB", Colorspace::SRGB),
        ("RGB", Colorspace::RGB),
        ("cmyk", Colorspace::CMYK),
    ] {
        let cmd = parse_args(&os(&["in.png", "-colorspace", name, "out.png"])).unwrap();
        let Command::Convert(inv) = cmd else {
            panic!("expected convert")
        };
        assert_eq!(
            inv.operations,
            vec![Operation::Colorspace(expected)],
            "{name}"
        );
    }
}

#[test]
fn convert_positional_no_options_missing_png() {
    // errors/missing-input argv form.
    let cmd = parse_args(&os(&["missing.png", "out.png"])).unwrap();
    assert_eq!(
        cmd,
        Command::Convert(ConvertInvocation {
            input: OsString::from("missing.png"),
            operations: vec![],
            output: OsString::from("out.png"),
        })
    );
}

#[test]
fn convert_gif_case_parses_output_pattern() {
    // gif-basic is out of the Phase 2 slice, but its argv shape still parses
    // (format rejection happens in the pipeline, not in the parser).
    let cmd = parse_args(&os(&["in.gif", "out-%d.png"])).unwrap();
    let Command::Convert(inv) = cmd else {
        panic!("expected convert")
    };
    assert_eq!(inv.input, OsString::from("in.gif"));
    assert_eq!(inv.output, OsString::from("out-%d.png"));
    assert!(inv.operations.is_empty());
}

#[test]
fn convert_options_before_input_has_no_input() {
    assert_eq!(
        parse_args(&os(&["-resize", "50%", "out.png"])),
        Err(CliError::MissingInput)
    );
}

#[test]
fn convert_missing_input_and_output() {
    assert_eq!(parse_args(&os(&[])), Err(CliError::MissingInput));
    assert_eq!(parse_args(&os(&["img.png"])), Err(CliError::MissingOutput));
}

#[test]
fn convert_multiple_inputs_rejected() {
    assert_eq!(
        parse_args(&os(&["a.png", "b.png", "c.png"])),
        Err(CliError::MultipleInputsUnsupported)
    );
    assert_eq!(
        parse_args(&os(&["a.png", "b.png", "-resize", "50%", "out.png"])),
        Err(CliError::MultipleInputsUnsupported)
    );
}

#[test]
fn convert_unknown_option() {
    assert_eq!(
        parse_args(&os(&["-bogus"])),
        Err(CliError::InvalidOption("-bogus".to_string()))
    );
    assert_eq!(
        parse_args(&os(&["-bogus", "img.png", "out.png"])),
        Err(CliError::InvalidOption("-bogus".to_string()))
    );
    assert_eq!(
        parse_args(&os(&["img.png", "-bogus", "out.png"])),
        Err(CliError::InvalidOption("-bogus".to_string()))
    );
    // Unknown option wins over positionals/validation.
    assert_eq!(
        parse_args(&os(&["img.png", "-bogus", "-resize"])),
        Err(CliError::InvalidOption("-bogus".to_string()))
    );
    // Error display is the verbatim IM line.
    assert_eq!(
        parse_args(&os(&["-bogus"])).unwrap_err().to_string(),
        "magick: invalid argument for option -bogus @ error/magick-cli.c/MagickImageCommand/1420."
    );
}

#[test]
fn convert_missing_option_values() {
    assert_eq!(
        parse_args(&os(&["-resize"])),
        Err(CliError::MissingOptionValue("-resize".to_string()))
    );
    assert_eq!(
        parse_args(&os(&["img.png", "-resize"])),
        Err(CliError::MissingOptionValue("-resize".to_string()))
    );
    for option in ["-colorspace", "-depth", "-quality"] {
        assert_eq!(
            parse_args(&os(&["img.png", option])),
            Err(CliError::MissingOptionValue(option.to_string()))
        );
    }
    // Next token being another option means the value is missing.
    assert_eq!(
        parse_args(&os(&["img.png", "-resize", "-strip", "out.png"])),
        Err(CliError::MissingOptionValue("-resize".to_string()))
    );
}

#[test]
fn convert_invalid_values_come_from_core_parsers() {
    for (args, variant) in [
        (
            vec!["img.png", "-colorspace", "bogus", "out.png"],
            "colorspace",
        ),
        (vec!["img.png", "-depth", "17", "out.png"], "depth"),
        (vec!["img.png", "-depth", "0", "out.png"], "depth"),
        (vec!["img.png", "-quality", "101", "out.png"], "quality"),
        (vec!["img.png", "-quality", "0", "out.png"], "quality"),
        (vec!["img.png", "-resize", "0%", "out.png"], "resize"),
        (vec!["img.png", "-resize", "bogus", "out.png"], "resize"),
    ] {
        let error = parse_args(&os(&args)).unwrap_err();
        match (variant, &error) {
            ("colorspace", CliError::InvalidColorspace(msg))
            | ("depth", CliError::InvalidDepth(msg))
            | ("quality", CliError::InvalidQuality(msg))
            | ("resize", CliError::InvalidResize(msg)) => {
                assert!(!msg.is_empty(), "detail message for {args:?}");
            }
            (_, other) => panic!("unexpected error for {args:?}: {other:?}"),
        }
        assert!(error.to_string().starts_with("magick: "), "{error}");
    }
}

#[test]
fn help_and_version_flags() {
    assert_eq!(parse_args(&os(&["-help"])), Ok(Command::Help));
    assert_eq!(parse_args(&os(&["--help"])), Ok(Command::Help));
    assert_eq!(parse_args(&os(&["-version"])), Ok(Command::Version));
    assert_eq!(parse_args(&os(&["--version"])), Ok(Command::Version));
    assert_eq!(parse_args(&os(&["img.png", "--help"])), Ok(Command::Help));
    assert_eq!(
        parse_args(&os(&["img.png", "-version"])),
        Ok(Command::Version)
    );
}

#[test]
fn identify_basic() {
    let cmd = parse_args(&os(&[
        "identify",
        "-format",
        "%m %wx%h %[colorspace] %z",
        "/tmp/in/image.png",
    ]))
    .unwrap();
    assert_eq!(
        cmd,
        Command::Identify(IdentifyInvocation {
            format: "%m %wx%h %[colorspace] %z".to_string(),
            inputs: vec![OsString::from("/tmp/in/image.png")],
        })
    );
}

#[test]
fn identify_format_anywhere_and_multiple_inputs() {
    let cmd = parse_args(&os(&["identify", "a.png", "-format", "%m", "b.jpg"])).unwrap();
    assert_eq!(
        cmd,
        Command::Identify(IdentifyInvocation {
            format: "%m".to_string(),
            inputs: vec![OsString::from("a.png"), OsString::from("b.jpg")],
        })
    );
}

#[test]
fn identify_errors() {
    // `-format` required in Phase 2 (frozen): absence -> MissingOptionValue.
    assert_eq!(
        parse_args(&os(&["identify", "/tmp/in/image.png"])),
        Err(CliError::MissingOptionValue("-format".to_string()))
    );
    assert_eq!(
        parse_args(&os(&["identify"])),
        Err(CliError::MissingOptionValue("-format".to_string()))
    );
    assert_eq!(
        parse_args(&os(&["identify", "-format"])),
        Err(CliError::MissingOptionValue("-format".to_string()))
    );
    // Format present but no inputs.
    assert_eq!(
        parse_args(&os(&["identify", "-format", "%m"])),
        Err(CliError::MissingInput)
    );
    // Unknown option.
    assert_eq!(
        parse_args(&os(&["identify", "-bogus", "/tmp/in/image.png"])),
        Err(CliError::InvalidOption("-bogus".to_string()))
    );
    assert_eq!(
        parse_args(&os(&[
            "identify",
            "-format",
            "%m",
            "-bogus",
            "/tmp/in/image.png"
        ])),
        Err(CliError::InvalidOption("-bogus".to_string()))
    );
}

#[test]
fn error_display_lines_are_single_compat_lines() {
    let errors = [
        CliError::InvalidOption("-bogus".to_string()),
        CliError::MissingOptionValue("-resize".to_string()),
        CliError::MissingInput,
        CliError::MissingOutput,
        CliError::MultipleInputsUnsupported,
        CliError::InvalidResize("bad".to_string()),
        CliError::InvalidColorspace("bad".to_string()),
        CliError::InvalidDepth("bad".to_string()),
        CliError::InvalidQuality("bad".to_string()),
        CliError::UnknownSubcommand("foo".to_string()),
        CliError::Io {
            message: compat::unable_open_image("missing.png"),
        },
        CliError::Decode {
            message: compat::no_decode_delegate("image.bin"),
        },
        CliError::Encode {
            message: compat::unable_write_image("out.xyz"),
        },
    ];
    for error in errors {
        let line = error.to_string();
        assert!(line.starts_with("magick: "), "{line}");
        assert!(!line.contains('\n'), "{line}");
        assert!(line.ends_with('.'), "{line}");
    }
}

#[test]
fn arbitrary_argv_never_panics() {
    use std::os::unix::ffi::OsStringExt;

    let cases: Vec<Vec<OsString>> = vec![
        vec![],
        vec![OsString::from("")],
        vec![OsString::from("-")],
        vec![OsString::from("--")],
        vec![OsString::from("-----")],
        vec![OsString::from("-resize=50%")],
        vec![OsString::from("-resize"), OsString::from("")],
        vec![OsString::from("-colorspace"), OsString::from("")],
        vec![OsString::from("identify"), OsString::from("")],
        vec![
            OsString::from("identify"),
            OsString::from("-format"),
            OsString::from(""),
        ],
        vec![OsString::from("éàü.png"), OsString::from("輸出.png")],
        vec![OsString::from_vec(vec![0xff, 0xfe, b'-', 0x80])],
        vec![
            OsString::from("img.png"),
            OsString::from_vec(vec![b'-', 0xff, 0xfe]),
        ],
        vec![OsString::from("img.png"), OsString::from("out.png")]
            .into_iter()
            .cycle()
            .take(100)
            .collect(),
        vec![
            OsString::from("-resize"),
            OsString::from("999999999999999999999999x99999999999999999999"),
        ],
        vec![
            OsString::from("-depth"),
            OsString::from("999999999999999999999999"),
        ],
        vec![
            OsString::from("-quality"),
            OsString::from("-999999999999999999"),
        ],
        vec![
            OsString::from("identify"),
            OsString::from("-format"),
            OsString::from("%m"),
            OsString::from("-"),
        ],
    ];
    for args in &cases {
        // Must return a Result, never panic, and never produce a non-`magick: `
        // error line.
        match parse_args(args) {
            Ok(_) => {}
            Err(error) => {
                let line = error.to_string();
                assert!(line.starts_with("magick: "), "args={args:?} line={line}");
            }
        }
    }
    // Spot-check one surprising input: a lone `-` is treated as a positional.
    let cmd = parse_args(&os(&["-", "-resize", "50%", "out.png"])).unwrap();
    let Command::Convert(inv) = cmd else {
        panic!("expected convert")
    };
    assert_eq!(inv.input, OsString::from("-"));
    assert_eq!(inv.output, OsString::from("out.png"));
}

#[test]
fn harness_argv_matrix_parses() {
    // Representative argv forms from the four in-scope suites.
    let png_basic = parse_args(&os(&["/tmp/in/image.png", "-resize", "50%", "out.png"])).unwrap();
    let Command::Convert(inv) = png_basic else {
        panic!("expected convert")
    };
    assert_eq!(
        inv.operations,
        vec![Operation::Resize(ResizeGeometry::Percent(50.0))]
    );

    let png_copy = parse_args(&os(&["/tmp/in/image.png", "out.png"])).unwrap();
    let Command::Convert(inv) = png_copy else {
        panic!("expected convert")
    };
    assert!(inv.operations.is_empty());

    let jpeg_basic =
        parse_args(&os(&["/tmp/in/image.jpg", "-resize", "64x64", "out.png"])).unwrap();
    let Command::Convert(inv) = jpeg_basic else {
        panic!("expected convert")
    };
    assert_eq!(
        inv.operations,
        vec![Operation::Resize(ResizeGeometry::Box {
            width: Some(64),
            height: Some(64),
            mode: magick_core::BoxMode::Fit,
        })]
    );

    let errors_missing = parse_args(&os(&["missing.png", "out.png"])).unwrap();
    assert!(matches!(errors_missing, Command::Convert(_)));
    assert_eq!(
        parse_args(&os(&["-bogus"])),
        Err(CliError::InvalidOption("-bogus".to_string()))
    );

    let identify_cmd = parse_args(&os(&[
        "identify",
        "-format",
        "%m %wx%h %[colorspace] %z",
        "/tmp/in/image.png",
    ]))
    .unwrap();
    let Command::Identify(inv) = identify_cmd else {
        panic!("expected identify")
    };
    assert_eq!(inv.format, "%m %wx%h %[colorspace] %z");
    assert_eq!(inv.inputs.len(), 1);
}
