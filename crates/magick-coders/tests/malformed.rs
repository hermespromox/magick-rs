//! Malformed-input regression tests (Task 15, spec §10).
//!
//! Every malformed PNG/JPEG/PPM input must return `Err` quickly (no hang, no
//! huge allocation, no panic). Oversized headers are crafted with a valid
//! CRC32 so the rejection is attributable to the dimension/allocation limits,
//! not merely to a checksum failure.

use std::time::{Duration, Instant};

use magick_coders::{decode, encode_jpeg, encode_png, CoderError, DecodeOptions, EncodeOptions};
use magick_core::{
    AlphaTrait, Colorspace, Depth, Error, Geometry, Image, Limits, RowRef, SampleFormat,
};

const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
const MAX_FAST: Duration = Duration::from_secs(2);

fn make_image(width: u32, height: u32, alpha: AlphaTrait) -> Image {
    let mut image = Image::new(
        Geometry { width, height },
        Colorspace::SRGB,
        alpha,
        SampleFormat::U8,
        Depth::BITS_8,
        &Limits::default(),
    )
    .unwrap();
    let channels = if alpha == AlphaTrait::None { 3 } else { 4 };
    let mut row = vec![0u8; width as usize * channels];
    for y in 0..height {
        for (x, sample) in row.iter_mut().enumerate() {
            *sample = ((y as usize * 31 + x * 17) % 251) as u8;
        }
        image.write_row(y, RowRef::U8(&row)).unwrap();
    }
    image
}

/// Small CRC-32/ISO-HDLC helper (PNG polynomial), no external crate.
fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut chunk = Vec::with_capacity(12 + data.len());
    chunk.extend_from_slice(&(data.len() as u32).to_be_bytes());
    chunk.extend_from_slice(kind);
    chunk.extend_from_slice(data);
    let mut crc_input = Vec::with_capacity(4 + data.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(data);
    chunk.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    chunk
}

/// Signature + IHDR only, with a valid CRC over the supplied dimensions.
fn minimal_png_ihdr(width: u32, height: u32) -> Vec<u8> {
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    // 8-bit, truecolor (RGB), deflate, adaptive filter, no interlace.
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut out = PNG_SIGNATURE.to_vec();
    out.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    out
}

fn assert_png_error(label: &'static str, error: CoderError) {
    assert!(
        matches!(
            error,
            CoderError::Truncated { format: "PNG" }
                | CoderError::InvalidData { format: "PNG", .. }
                | CoderError::Limit(_)
        ),
        "{label}: unexpected error class {error:?}"
    );
}

fn assert_jpeg_error(label: &'static str, error: CoderError) {
    assert!(
        matches!(
            error,
            CoderError::Truncated { format: "JPEG" }
                | CoderError::InvalidData { format: "JPEG", .. }
                | CoderError::Limit(_)
        ),
        "{label}: unexpected error class {error:?}"
    );
}

#[test]
fn png_malformed_header_crc_and_truncation_are_rejected_fast() {
    let opts = DecodeOptions::default();
    let image = make_image(17, 13, AlphaTrait::None);
    let valid = encode_png(&image, &EncodeOptions::default()).unwrap();
    assert!(valid.len() > 48, "encoded PNG unexpectedly short");
    // IHDR: length at 8..12, type at 12..16, data at 16..29, CRC at 29..33.
    assert_eq!(
        crc32(&valid[12..29]),
        u32::from_be_bytes([valid[29], valid[30], valid[31], valid[32]])
    );

    // Truncated PNG: prefix of a valid encoding.
    let truncated = &valid[..48];
    let started = Instant::now();
    let err = decode(truncated, Some("png"), &opts).unwrap_err();
    assert!(
        started.elapsed() < MAX_FAST,
        "truncated PNG slow: {:?}",
        started.elapsed()
    );
    assert_png_error("truncated png", err);

    // Corrupted CRC: flip a byte of the IHDR CRC (bytes 29..33).
    let mut bad_crc = valid.clone();
    bad_crc[29] ^= 0x01;
    let started = Instant::now();
    let err = decode(&bad_crc, Some("png"), &opts).unwrap_err();
    assert!(started.elapsed() < MAX_FAST);
    assert_png_error("bad crc", err);

    // Corrupted IDAT payload: flip a byte after the IHDR.
    let mut bad_payload = valid.clone();
    let middle = bad_payload.len() / 2;
    bad_payload[middle] ^= 0xFF;
    let started = Instant::now();
    let err = decode(&bad_payload, Some("png"), &opts).unwrap_err();
    assert!(started.elapsed() < MAX_FAST);
    assert_png_error("corrupt payload", err);

    // IHDR width = 0 with a valid CRC.
    let zero_width = minimal_png_ihdr(0, 13);
    let started = Instant::now();
    let err = decode(&zero_width, Some("png"), &opts).unwrap_err();
    assert!(started.elapsed() < MAX_FAST);
    assert_png_error("zero width", err);

    // IHDR huge width and huge height with valid CRC: rejected before alloc.
    for (width, height) in [
        (0xFFFF_FFFF, 13u32),
        (17, 0xFFFF_FFFF),
        (1_000_000, 1_000_000),
    ] {
        let huge = minimal_png_ihdr(width, height);
        let started = Instant::now();
        let err = decode(&huge, Some("png"), &opts).unwrap_err();
        let elapsed = started.elapsed();
        assert!(
            elapsed < MAX_FAST,
            "huge IHDR {width}x{height} took {elapsed:?}"
        );
        assert!(
            matches!(err, CoderError::Limit(Error::DimensionLimitExceeded { .. })),
            "huge IHDR {width}x{height} -> {err:?}"
        );
    }
}

#[test]
fn png_limits_reject_17x13_before_allocation() {
    let image = make_image(17, 13, AlphaTrait::None);
    let valid = encode_png(&image, &EncodeOptions::default()).unwrap();

    let dim_opts = DecodeOptions {
        limits: Limits::with_dimensions(8, 8),
        ..DecodeOptions::default()
    };
    let started = Instant::now();
    let err = decode(&valid, Some("png"), &dim_opts).unwrap_err();
    assert!(started.elapsed() < MAX_FAST);
    assert!(
        matches!(err, CoderError::Limit(Error::DimensionLimitExceeded { .. })),
        "png 8x8 limit -> {err:?}"
    );

    let mem_opts = DecodeOptions {
        limits: Limits::with_memory(32),
        ..DecodeOptions::default()
    };
    let started = Instant::now();
    let err = decode(&valid, Some("png"), &mem_opts).unwrap_err();
    assert!(started.elapsed() < MAX_FAST);
    assert!(
        matches!(err, CoderError::Limit(_)),
        "png 32-byte memory limit -> {err:?}"
    );
}

#[test]
fn jpeg_malformed_truncated_soi_random_and_limits_are_rejected_fast() {
    let opts = DecodeOptions::default();
    let image = make_image(17, 13, AlphaTrait::None);
    let opts90 = EncodeOptions {
        quality: Some(90),
        ..EncodeOptions::default()
    };
    let valid = encode_jpeg(&image, &opts90).unwrap();
    assert!(valid.len() > 64, "encoded JPEG unexpectedly short");

    // Truncated valid JPEG at several cut points.
    for cut in [1usize, 2, 8, 32, valid.len() / 2, valid.len() - 8] {
        let truncated = &valid[..cut];
        let started = Instant::now();
        let result = decode(truncated, Some("jpeg"), &opts);
        let elapsed = started.elapsed();
        assert!(elapsed < MAX_FAST, "jpeg cut {cut} slow: {elapsed:?}");
        let err = result.expect_err("truncated jpeg must fail");
        assert_jpeg_error("truncated jpeg", err);
    }

    // SOI only ([FF D8] and [FF D8 FF]).
    for soi in [&[0xFFu8, 0xD8][..], &[0xFFu8, 0xD8, 0xFF][..]] {
        let started = Instant::now();
        let err = decode(soi, Some("jpeg"), &opts).unwrap_err();
        assert!(started.elapsed() < MAX_FAST);
        assert_jpeg_error("soi only", err);
    }

    // Random bytes with PNG / JPEG / no hint.
    let random: Vec<u8> = (0..256u32)
        .map(|i| (i.wrapping_mul(73).wrapping_add(19) % 251) as u8 ^ 0x5A)
        .collect();
    for hint in [Some("png"), Some("jpeg"), None] {
        let started = Instant::now();
        let err = decode(&random, hint, &opts).unwrap_err();
        assert!(started.elapsed() < MAX_FAST);
        match hint {
            Some("png") => assert_png_error("random png", err),
            Some("jpeg") => assert_jpeg_error("random jpeg", err),
            _ => assert!(
                matches!(err, CoderError::UnknownFormat { .. }),
                "random no hint -> {err:?}"
            ),
        }
    }

    // Limits on a valid 17x13 JPEG.
    let dim_opts = DecodeOptions {
        limits: Limits::with_dimensions(8, 8),
        ..DecodeOptions::default()
    };
    let started = Instant::now();
    let err = decode(&valid, Some("jpeg"), &dim_opts).unwrap_err();
    assert!(started.elapsed() < MAX_FAST);
    assert!(
        matches!(err, CoderError::Limit(Error::DimensionLimitExceeded { .. })),
        "jpeg 8x8 limit -> {err:?}"
    );

    let mem_opts = DecodeOptions {
        limits: Limits::with_memory(32),
        ..DecodeOptions::default()
    };
    let started = Instant::now();
    let err = decode(&valid, Some("jpeg"), &mem_opts).unwrap_err();
    assert!(started.elapsed() < MAX_FAST);
    assert!(
        matches!(err, CoderError::Limit(_)),
        "jpeg 32-byte memory limit -> {err:?}"
    );
}

#[test]
fn ppm_malformed_headers_and_payloads_are_rejected_fast() {
    let cases: &[(&'static str, &[u8])] = &[
        ("empty", b""),
        ("magic only", b"P6"),
        ("magic newline", b"P6\n"),
        ("missing height", b"P6\n17\n"),
        ("missing maxval", b"P6\n17 13\n"),
        ("zero width", b"P6\n0 13\n255\n"),
        ("zero height", b"P5\n17 0\n255\n"),
        ("maxval zero", b"P6\n1 1\n0\n"),
        ("maxval too large", b"P6\n1 1\n65536\n"),
        ("maxval overflow", b"P6\n1 1\n999999999999\n"),
        ("non numeric dim", b"P6\nabc 13\n255\n"),
        ("negative dim", b"P6\n-17 13\n255\n"),
        ("bad separator", b"P6\n1 1\n255x\x00\x00\x00"),
        ("truncated payload", b"P6\n17 13\n255\n\x01\x02\x03"),
        ("sample over maxval", b"P5\n1 1\n7\n\x09"),
        ("p7 unsupported", b"P7\nWIDTH 1\nHEIGHT 1\n"),
        ("binary garbage", b"\x00\x01\x02\x03not a ppm"),
    ];
    for (label, bytes) in cases {
        let started = Instant::now();
        let result = decode(bytes, Some("ppm"), &DecodeOptions::default());
        let elapsed = started.elapsed();
        assert!(elapsed < MAX_FAST, "{label}: slow ({elapsed:?})");
        assert!(result.is_err(), "{label}: expected Err, got {result:?}");
    }
}
