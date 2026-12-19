use magick_harness::raster::*;
use std::fs;
use std::path::PathBuf;

fn corpus_file(relative: &str) -> Vec<u8> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../corpus")
        .join(relative);
    fs::read(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

#[test]
fn ppm_decodes_to_u8_raster() {
    let r = decode_to_raster(b"P3\n2 1\n255\n10 20 30\n40 50 60\n", "ppm").unwrap();
    assert_eq!(
        r.shape(),
        RasterShape {
            width: 2,
            height: 1,
            colorspace: Colorspace::RGB
        }
    );
    match r.storage {
        SampleStorage::U8(v) => assert_eq!(v, vec![10, 20, 30, 40, 50, 60]),
        _ => panic!("u8 expected"),
    }
}

#[test]
fn p2_graymap_decodes_to_gray() {
    let r = decode_to_raster(b"P2\n2 1\n255\n7 8\n", "pgm").unwrap();
    assert_eq!(
        r.shape(),
        RasterShape {
            width: 2,
            height: 1,
            colorspace: Colorspace::Gray
        }
    );
    match r.storage {
        SampleStorage::U8(v) => assert_eq!(v, vec![7, 8]),
        _ => panic!("u8 expected"),
    }
}

#[test]
fn unknown_format_is_error() {
    assert!(decode_to_raster(b"xxxx", "exr")
        .unwrap_err()
        .starts_with("unsupported format:"));
}

#[test]
fn channels_match_colorspace() {
    let gray = decode_to_raster(b"P5\n2 1\n255\n7 8\n", "pgm").unwrap();
    assert_eq!(gray.colorspace, Colorspace::Gray);
    assert_eq!(gray.channels(), 1);
    let rgb = decode_to_raster(b"P3\n1 1\n255\n1 2 3\n", "ppm").unwrap();
    assert_eq!(rgb.channels(), 3);
    assert_eq!(Colorspace::RGBA.channels(), 4);
    assert_eq!(Colorspace::CMYKA.channels(), 5);
    assert_eq!(Colorspace::Unknown.channels(), 0);
}

#[test]
fn sixteen_bit_pnm_decodes_to_u16() {
    let bytes = corpus_file("synthetic/pnm-rgb-u16/image.ppm");
    let r = decode_to_raster(&bytes, "ppm").unwrap();
    assert_eq!(r.colorspace, Colorspace::RGB);
    match r.storage {
        SampleStorage::U16(v) => {
            assert_eq!(v.len() as u32, r.width * r.height * 3);
            assert!(v.iter().any(|&sample| sample > 255));
        }
        _ => panic!("u16 expected"),
    }
}

#[test]
fn sixteen_bit_png_decodes_to_u16() {
    let bytes = corpus_file("synthetic/png-rgb@q16/image.png");
    let r = decode_to_raster(&bytes, "png").unwrap();
    assert_eq!(r.colorspace, Colorspace::RGB);
    match r.storage {
        SampleStorage::U16(v) => assert_eq!(v.len() as u32, r.width * r.height * 3),
        _ => panic!("u16 expected"),
    }
}

#[test]
fn png_rgba_decodes_with_alpha() {
    let bytes = corpus_file("synthetic/png-rgba@q16/image.png");
    let r = decode_to_raster(&bytes, "png").unwrap();
    assert_eq!(r.colorspace, Colorspace::RGBA);
    assert_eq!(r.channels(), 4);
    match r.storage {
        SampleStorage::U8(v) => assert_eq!(v.len() as u32, r.width * r.height * 4),
        _ => panic!("u8 expected"),
    }
}

#[test]
fn animated_gif_decodes_first_frame() {
    let bytes = corpus_file("synthetic/gif-3frame@q16/image.gif");
    let r = decode_to_raster(&bytes, "gif").unwrap();
    assert_eq!(r.colorspace, Colorspace::RGBA);
    assert!(r.width > 0 && r.height > 0);
    match r.storage {
        SampleStorage::U8(v) => assert_eq!(v.len() as u32, r.width * r.height * 4),
        _ => panic!("u8 expected"),
    }
}

#[test]
fn jpeg_tiff_webp_bmp_pam_decode() {
    for (path, hint) in [
        ("synthetic/jpeg-420@q16/image.jpg", "jpeg"),
        ("synthetic/tiff-lzw@q16/image.tiff", "tiff"),
        ("synthetic/webp-lossless@q16/image.webp", "webp"),
        ("synthetic/bmp-plain@q16/image.bmp", "bmp"),
        ("synthetic/pam-rgba-u8/image.pam", "pam"),
        ("synthetic/pam-gray-alpha-u8/image.pam", "pam"),
        ("synthetic/pam-cmyk-u8/image.pam", "pam"),
        ("synthetic/gif-single@q16/image.gif", "gif"),
    ] {
        let bytes = corpus_file(path);
        let r = decode_to_raster(&bytes, hint).unwrap_or_else(|e| panic!("{path}: {e}"));
        assert!(r.width > 0 && r.height > 0, "{path} empty");
        assert_eq!(
            r.channels() * r.width * r.height,
            match &r.storage {
                SampleStorage::U8(v) => v.len() as u32,
                SampleStorage::U16(v) => v.len() as u32,
                SampleStorage::F32(v) => v.len() as u32,
            },
            "{path} sample count"
        );
    }
}

fn pam_bytes(header: &str, samples: &[u8]) -> Vec<u8> {
    let mut bytes = header.as_bytes().to_vec();
    bytes.extend_from_slice(samples);
    bytes
}

#[test]
fn pam_rgb_decodes_and_validates_header() {
    let bytes = pam_bytes(
        "P7\nWIDTH 1\nHEIGHT 1\nDEPTH 3\nMAXVAL 255\nTUPLTYPE RGB\nENDHDR\n",
        &[10, 20, 30],
    );
    let r = decode_to_raster(&bytes, "pam").unwrap();
    assert_eq!(
        r.shape(),
        RasterShape {
            width: 1,
            height: 1,
            colorspace: Colorspace::RGB
        }
    );
    match r.storage {
        SampleStorage::U8(v) => assert_eq!(v, vec![10, 20, 30]),
        _ => panic!("u8 expected"),
    }
}

#[test]
fn pam_inconsistent_depth_is_error() {
    let bytes = pam_bytes(
        "P7\nWIDTH 1\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB\nENDHDR\n",
        &[10, 20, 30, 40],
    );
    let err = decode_to_raster(&bytes, "pam").unwrap_err();
    assert!(err.contains("DEPTH"), "unexpected error: {err}");
}

#[test]
fn pam_cmyk_converts_to_rgb() {
    let bytes = pam_bytes(
        "P7\nWIDTH 1\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE CMYK\nENDHDR\n",
        &[51, 102, 153, 204],
    );
    let r = decode_to_raster(&bytes, "pam").unwrap();
    assert_eq!(r.colorspace, Colorspace::RGB);
    assert_eq!(r.channels(), 3);
    match r.storage {
        SampleStorage::U8(v) => assert_eq!(v, vec![41, 31, 20]),
        _ => panic!("u8 expected"),
    }
}

#[test]
fn pam_cmyka_converts_to_rgba() {
    let bytes = pam_bytes(
        "P7\nWIDTH 1\nHEIGHT 1\nDEPTH 5\nMAXVAL 255\nTUPLTYPE CMYK_ALPHA\nENDHDR\n",
        &[51, 102, 153, 204, 128],
    );
    let r = decode_to_raster(&bytes, "pam").unwrap();
    assert_eq!(r.colorspace, Colorspace::RGBA);
    assert_eq!(r.channels(), 4);
    match r.storage {
        SampleStorage::U8(v) => assert_eq!(v, vec![41, 31, 20, 128]),
        _ => panic!("u8 expected"),
    }
}

#[test]
fn decode_errors_on_corrupt_bytes() {
    assert!(decode_to_raster(b"not an image", "png").is_err());
}

#[test]
fn from_fuzz_bytes_selects_storage_without_panicking() {
    let rgb = Raster::from_fuzz_bytes(&[0, 2, 1, 2, 3]);
    assert_eq!(rgb.colorspace, Colorspace::RGB);
    assert_eq!(
        rgb.shape(),
        RasterShape {
            width: 1,
            height: 1,
            colorspace: Colorspace::RGB
        }
    );
    match rgb.storage {
        SampleStorage::U8(v) => assert_eq!(v, vec![1, 2, 3]),
        _ => panic!("u8 expected"),
    }

    let gray16 = Raster::from_fuzz_bytes(&[1, 0, 1, 0, 2, 0, 3, 0]);
    assert_eq!(gray16.colorspace, Colorspace::Gray);
    assert_eq!(gray16.width, 3);
    match gray16.storage {
        SampleStorage::U16(v) => assert_eq!(v, vec![1, 2, 3]),
        _ => panic!("u16 expected"),
    }

    let rgba_f32 = Raster::from_fuzz_bytes(&[2, 3, 0, 0, 128, 63, 0, 0, 0, 64]);
    assert_eq!(rgba_f32.colorspace, Colorspace::RGBA);
    match rgba_f32.storage {
        SampleStorage::F32(v) => {
            assert_eq!(v.len(), 2);
            assert_eq!(v[0], 1.0);
            assert_eq!(v[1], 2.0);
        }
        _ => panic!("f32 expected"),
    }

    // Partial pixels and empty input must not panic.
    let _ = Raster::from_fuzz_bytes(&[]);
    let _ = Raster::from_fuzz_bytes(&[1, 2, 3]);
    let _ = Raster::from_fuzz_bytes(&[2, 4, 1, 2]);
}

/// Regression for the CI `ppm_decode` fuzz timeout: this 24-byte input (1 selector byte + 23-byte PNM header)
/// made the `image` crate allocate ~22M x 22 pixels and decode for >5 s
/// (libFuzzer `-timeout=5` failure, artifact `timeout-5f9618f9...`). Decode
/// limits must reject it immediately with an error.
#[test]
fn decode_rejects_oversized_pnm_header_found_by_fuzzer() {
    let trigger: [u8; 24] = [
        1, 80, 50, 50, 50, 50, 50, 50, 49, 50, 50, 13, 50, 50, 13, 50, 50, 13, 49, 13, 9, 13, 13,
        13,
    ];
    // Byte 0 is the fuzz-target selector; the decoder itself receives bytes 1.. .
    let payload = &trigger[1..];
    let started = std::time::Instant::now();
    match decode_to_raster(payload, "jpeg") {
        Ok(raster) => panic!(
            "oversized PNM header must be rejected, got {}x{}",
            raster.width, raster.height
        ),
        Err(message) => assert!(
            message.contains("decode error"),
            "unexpected error message: {message}"
        ),
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "rejection must be immediate, took {:?}",
        started.elapsed()
    );
    // Second fuzz artifact (17 bytes, selector 203 -> "tiff" + local PAM):
    // ASCII PNM `P2` declaring 9111x2911 with only a few bytes of data.
    let ascii_trigger: [u8; 17] = [
        203, 80, 50, 57, 49, 49, 49, 11, 50, 57, 49, 49, 11, 51, 49, 49, 50,
    ];
    let started = std::time::Instant::now();
    match decode_to_raster(&ascii_trigger[1..], "tiff") {
        Ok(raster) => panic!(
            "oversized ASCII PNM must be rejected, got {}x{}",
            raster.width, raster.height
        ),
        Err(message) => assert!(message.contains("decode error"), "unexpected: {message}"),
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "rejection must be immediate, took {:?}",
        started.elapsed()
    );
    // The unbounded decode returned 22222122 x 22: verify the bound is part of
    // the public contract and that a valid small image still decodes.
    assert!(decode_to_raster(&corpus_file("synthetic/png-rgb@q16/image.png"), "png").is_ok());
    // A valid small ASCII PNM must still decode through the validator.
    let valid_p2 = b"P2\n2 1\n255\n0 128\n";
    let raster = decode_to_raster(valid_p2, "pnm").expect("valid P2 must decode");
    assert_eq!((raster.width, raster.height), (2, 1));
}
