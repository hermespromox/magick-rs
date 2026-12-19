//! Integration tests for `magick-ops` (Task 10): `colorspace`, `depth`,
//! `strip`, `set_quality` on the `magick-core` model.
//!
//! These tests validate model semantics only; ImageMagick differential parity
//! is not claimed until recorded cases exist (Task 16).

use magick_core::{
    quantize, AlphaTrait, Colorspace, Depth, Error, Geometry, Image, Limits, PixelIntensityMethod,
    RowMut, RowRef, SampleFormat,
};

fn make_image(
    width: u32,
    height: u32,
    colorspace: Colorspace,
    alpha: AlphaTrait,
    format: SampleFormat,
    depth: Depth,
) -> Image {
    Image::new(
        Geometry::new(width, height).unwrap(),
        colorspace,
        alpha,
        format,
        depth,
        &Limits::default(),
    )
    .unwrap()
}

fn read_u16(image: &Image, width: usize, channels: usize) -> Vec<u16> {
    let mut row = vec![0u16; width * channels];
    image.read_row(0, &mut RowMut::U16(&mut row)).unwrap();
    row
}

fn read_u8(image: &Image, width: usize, channels: usize) -> Vec<u8> {
    let mut row = vec![0u8; width * channels];
    image.read_row(0, &mut RowMut::U8(&mut row)).unwrap();
    row
}

fn read_f32(image: &Image, width: usize, channels: usize) -> Vec<f32> {
    let mut row = vec![0.0f32; width * channels];
    image.read_row(0, &mut RowMut::F32(&mut row)).unwrap();
    row
}

// ---------------------------------------------------------------------------
// colorspace
// ---------------------------------------------------------------------------

#[test]
fn colorspace_gray_to_rgb_replicates_and_preserves_input() {
    let mut input = make_image(
        2,
        1,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    input.write_row(0, RowRef::U16(&[32_768, 65_535])).unwrap();

    let out = magick_ops::colorspace(&input, Colorspace::SRGB).unwrap();
    assert_eq!(out.colorspace(), Colorspace::SRGB);
    assert_eq!(out.channels(), 3);
    assert_eq!(out.format(), SampleFormat::U16);
    assert_eq!(
        read_u16(&out, 2, 3),
        [32_768, 32_768, 32_768, 65_535, 65_535, 65_535]
    );
    out.validate().unwrap();

    // Input untouched (isolation).
    assert_eq!(input.colorspace(), Colorspace::Gray);
    assert_eq!(input.channels(), 1);
    assert_eq!(read_u16(&input, 2, 1), [32_768, 65_535]);
}

#[test]
fn colorspace_rgb_to_gray_uses_centralized_intensity_rule() {
    // Default intensity is Undefined, which follows the single centralized
    // rule in magick_core::rgb_to_gray (Rec.709 luma pending Task 16).
    let mut input = make_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::F32,
        Depth::BITS_16,
    );
    input.write_row(0, RowRef::F32(&[0.25, 0.5, 0.75])).unwrap();

    let expected_f64 = 0.212_656 * 0.25 + 0.715_158 * 0.5 + 0.072_186 * 0.75;
    let out = magick_ops::colorspace(&input, Colorspace::Gray).unwrap();
    assert_eq!(out.colorspace(), Colorspace::Gray);
    assert_eq!(out.channels(), 1);
    let pixel = out.pixel(0, 0).unwrap();
    assert_eq!(pixel.red, f64::from(expected_f64 as f32));
    out.validate().unwrap();

    // Explicit non-default method is honoured (centralized rule).
    let mut averaged = make_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::F32,
        Depth::BITS_16,
    );
    averaged.header_mut().intensity = PixelIntensityMethod::Average;
    averaged
        .write_row(0, RowRef::F32(&[0.25, 0.5, 0.75]))
        .unwrap();
    let out = magick_ops::colorspace(&averaged, Colorspace::LinearGray).unwrap();
    assert_eq!(out.colorspace(), Colorspace::LinearGray);
    assert_eq!(out.pixel(0, 0).unwrap().red, 0.5);
}

#[test]
fn colorspace_gray_alpha_to_rgba_preserves_alpha_trait_and_values() {
    let mut input = make_image(
        1,
        1,
        Colorspace::Gray,
        AlphaTrait::Straight,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    input.write_row(0, RowRef::U16(&[32_768, 16_384])).unwrap();

    let out = magick_ops::colorspace(&input, Colorspace::RGB).unwrap();
    assert_eq!(out.colorspace(), Colorspace::RGB);
    assert_eq!(out.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(out.channels(), 4);
    let pixel = out.pixel(0, 0).unwrap();
    assert_eq!(pixel.red, 32_768.0 / 65_535.0);
    assert_eq!(pixel.green, pixel.red);
    assert_eq!(pixel.blue, pixel.red);
    assert_eq!(pixel.alpha, 16_384.0 / 65_535.0);
    out.validate().unwrap();
}

#[test]
fn colorspace_cmyk_to_rgb_white_black_and_alpha() {
    let mut input = make_image(
        2,
        1,
        Colorspace::CMYK,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    // c,m,y,k = 0,0,0,0 -> white; 0,0,0,1 -> black.
    input
        .write_row(0, RowRef::U16(&[0, 0, 0, 0, 0, 0, 0, 65_535]))
        .unwrap();
    let out = magick_ops::colorspace(&input, Colorspace::SRGB).unwrap();
    assert_eq!(out.colorspace(), Colorspace::SRGB);
    assert_eq!(out.channels(), 3);
    assert_eq!(read_u16(&out, 2, 3), [65_535, 65_535, 65_535, 0, 0, 0]);

    // CMYK + alpha: alpha channel survives the conversion.
    let mut with_alpha = make_image(
        1,
        1,
        Colorspace::CMYK,
        AlphaTrait::Straight,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    with_alpha
        .write_row(0, RowRef::U16(&[0, 0, 0, 65_535, 16_384]))
        .unwrap();
    let out = magick_ops::colorspace(&with_alpha, Colorspace::RGB).unwrap();
    assert_eq!(out.channels(), 4);
    let pixel = out.pixel(0, 0).unwrap();
    assert_eq!(pixel.red, 0.0);
    assert_eq!(pixel.green, 0.0);
    assert_eq!(pixel.blue, 0.0);
    assert_eq!(pixel.alpha, 16_384.0 / 65_535.0);
    out.validate().unwrap();
}

#[test]
fn colorspace_preserves_metadata_and_header_fields() {
    let mut input = make_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    input.write_row(0, RowRef::U16(&[1, 2, 3])).unwrap();
    input
        .metadata_mut()
        .set_profile("ICC", vec![0u8, 1, 255])
        .unwrap();
    input.metadata_mut().set_property("comment", "hello");
    input
        .metadata_mut()
        .set_artifact("png:compression-level", "9");
    input.header_mut().quality = 55;
    input.header_mut().magick = Some("PNG".to_string());

    let out = magick_ops::colorspace(&input, Colorspace::Gray).unwrap();
    assert_eq!(
        out.metadata().profile("icc").unwrap().data.as_ref(),
        &[0u8, 1, 255]
    );
    assert_eq!(out.metadata().comment(), Some("hello"));
    assert_eq!(out.metadata().artifact("png:compression-level"), Some("9"));
    assert_eq!(out.header().quality, 55);
    assert_eq!(out.header().magick.as_deref(), Some("PNG"));
    out.validate().unwrap();

    // Input metadata untouched.
    assert_eq!(input.colorspace(), Colorspace::SRGB);
    assert!(input.metadata().profile("icc").is_some());
}

#[test]
fn colorspace_same_family_identity_preserves_f32_bits() {
    let mut input = make_image(
        1,
        1,
        Colorspace::RGB,
        AlphaTrait::None,
        SampleFormat::F32,
        Depth::BITS_16,
    );
    let nan_payload = f32::from_bits(0x7fc0_0042);
    input
        .write_row(0, RowRef::F32(&[nan_payload, f32::INFINITY, -0.0]))
        .unwrap();

    // Identity and metadata-only SRGB change keep samples bit-identical.
    for target in [Colorspace::RGB, Colorspace::SRGB] {
        let out = magick_ops::colorspace(&input, target).unwrap();
        assert_eq!(out.colorspace(), target);
        let row = read_f32(&out, 1, 3);
        assert_eq!(row[0].to_bits(), nan_payload.to_bits());
        assert_eq!(row[1].to_bits(), f32::INFINITY.to_bits());
        assert_eq!(row[2].to_bits(), (-0.0f32).to_bits());
    }
    // Input untouched.
    let row = read_f32(&input, 1, 3);
    assert_eq!(row[0].to_bits(), nan_payload.to_bits());
    assert_eq!(row[2].to_bits(), (-0.0f32).to_bits());
}

#[test]
fn colorspace_rejects_unsupported_target_and_source() {
    let input = make_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    let err = magick_ops::colorspace(&input, Colorspace::Lab).unwrap_err();
    assert!(matches!(err, Error::UnsupportedColorspace(Colorspace::Lab)));
    assert_eq!(input.colorspace(), Colorspace::SRGB);

    let err = magick_ops::colorspace(&input, Colorspace::XYZ).unwrap_err();
    assert!(matches!(err, Error::UnsupportedColorspace(Colorspace::XYZ)));
}

// ---------------------------------------------------------------------------
// depth
// ---------------------------------------------------------------------------

#[test]
fn depth_u16_to_8_is_lattice_and_matches_scale_quantum_to_char() {
    let mut input = make_image(
        6,
        1,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    let values = [0u16, 128, 129, 32_768, 12_345, 65_535];
    input.write_row(0, RowRef::U16(&values)).unwrap();

    let out = magick_ops::depth(&input, Depth::BITS_8).unwrap();
    assert_eq!(out.format(), SampleFormat::U16);
    assert_eq!(out.depth(), Depth::BITS_8);
    assert_eq!(out.colorspace(), Colorspace::Gray);
    let row = read_u16(&out, 6, 1);
    for (got, &q) in row.iter().zip(&values) {
        assert_eq!(
            *got % 257,
            0,
            "q={q} -> {got} is not an 8-bit lattice value"
        );
        let expected = quantize::u8_to_u16(quantize::scale_quantum_to_char(q));
        assert_eq!(*got, expected, "q={q}");
    }
    assert_eq!(row[0], 0);
    assert_eq!(row[3], 32_896);
    assert_eq!(row[5], 65_535);
    out.validate().unwrap();

    // Input untouched.
    assert_eq!(input.depth(), Depth::BITS_16);
    assert_eq!(read_u16(&input, 6, 1), values);
}

#[test]
fn depth_u16_to_16_is_identity_on_8bit_lattice() {
    let values: Vec<u16> = (0..=255u16).map(|v| v * 257).collect();
    let mut input = make_image(
        256,
        1,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    input.write_row(0, RowRef::U16(&values)).unwrap();
    let out = magick_ops::depth(&input, Depth::BITS_16).unwrap();
    assert_eq!(out.depth(), Depth::BITS_16);
    assert_eq!(read_u16(&out, 256, 1), values);
}

#[test]
fn depth_u16_functional_endpoints_bits1_and_bits16() {
    let mut input = make_image(
        4,
        1,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    let values = [0u16, 1, 32_768, 65_535];
    input.write_row(0, RowRef::U16(&values)).unwrap();
    let out = magick_ops::depth(&input, Depth::BITS_1).unwrap();
    assert_eq!(out.depth(), Depth::BITS_1);
    assert_eq!(read_u16(&out, 4, 1), [0, 0, 65_535, 65_535]);

    // BITS_16 identity on the same arbitrary values.
    let out = magick_ops::depth(&input, Depth::BITS_16).unwrap();
    assert_eq!(out.depth(), Depth::BITS_16);
    assert_eq!(read_u16(&out, 4, 1), values);
}

#[test]
fn depth_u8_quantizes_within_lattice_and_rejects_deeper_than_storage() {
    let mut input = make_image(
        4,
        1,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    );
    input.write_row(0, RowRef::U8(&[0, 17, 128, 255])).unwrap();

    let out = magick_ops::depth(&input, Depth::BITS_4).unwrap();
    assert_eq!(out.format(), SampleFormat::U8);
    assert_eq!(out.depth(), Depth::BITS_4);
    // 4-bit levels expanded exactly to 0..255 (max 15, 255/15 = 17).
    assert_eq!(read_u8(&out, 4, 1), [0, 17, 136, 255]);
    out.validate().unwrap();

    let out = magick_ops::depth(&input, Depth::BITS_1).unwrap();
    assert_eq!(out.depth(), Depth::BITS_1);
    assert_eq!(read_u8(&out, 4, 1), [0, 0, 255, 255]);

    let out = magick_ops::depth(&input, Depth::BITS_8).unwrap();
    assert_eq!(read_u8(&out, 4, 1), [0, 17, 128, 255]);

    // Depth > storage capacity errors cleanly (no panic, input untouched).
    let err = magick_ops::depth(&input, Depth::BITS_16).unwrap_err();
    assert!(matches!(
        err,
        Error::DepthExceedsFormat {
            depth: 16,
            format: SampleFormat::U8
        }
    ));
    assert_eq!(input.depth(), Depth::BITS_8);
    assert_eq!(read_u8(&input, 4, 1), [0, 17, 128, 255]);
}

#[test]
fn depth_f32_clamps_nan_inf_to_lattice() {
    let mut input = make_image(
        6,
        1,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::F32,
        Depth::BITS_16,
    );
    input
        .write_row(
            0,
            RowRef::F32(&[0.25, 0.5, 1.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY]),
        )
        .unwrap();

    let out = magick_ops::depth(&input, Depth::BITS_8).unwrap();
    assert_eq!(out.format(), SampleFormat::F32);
    assert_eq!(out.depth(), Depth::BITS_8);
    let row = read_f32(&out, 6, 1);
    let lattice = [64u32, 128, 255, 0, 255, 0];
    for (got, &d) in row.iter().zip(&lattice) {
        let expected = (f64::from(d) / 255.0) as f32;
        assert_eq!(got.to_bits(), expected.to_bits());
    }
    assert_eq!(row[0], 64.0f32 / 255.0);
    assert_eq!(row[1], 128.0f32 / 255.0);
    assert_eq!(row[2], 1.0);
    assert_eq!(row[3], 0.0);
    assert_eq!(row[4], 1.0);
    assert_eq!(row[5], 0.0);
    out.validate().unwrap();

    // Input untouched: NaN/Inf/out-of-range remain in F32 storage.
    let row = read_f32(&input, 6, 1);
    assert_eq!(row[0].to_bits(), 0.25f32.to_bits());
    assert_eq!(row[1].to_bits(), 0.5f32.to_bits());
    assert_eq!(row[2].to_bits(), 1.5f32.to_bits());
    assert!(row[3].is_nan());
    assert_eq!(row[4].to_bits(), f32::INFINITY.to_bits());
    assert_eq!(row[5].to_bits(), f32::NEG_INFINITY.to_bits());
    assert_eq!(input.depth(), Depth::BITS_16);
}

#[test]
fn depth_f32_negative_and_neg_zero_and_4bit_lattice() {
    let mut input = make_image(
        3,
        1,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::F32,
        Depth::BITS_16,
    );
    input
        .write_row(0, RowRef::F32(&[-0.25, -0.0, 2.5]))
        .unwrap();
    let out = magick_ops::depth(&input, Depth::BITS_4).unwrap();
    let row = read_f32(&out, 3, 1);
    assert_eq!(row, [0.0, 0.0, 1.0]);

    // 0.5 on a 4-bit lattice -> 8/15.
    let mut mid = make_image(
        1,
        1,
        Colorspace::Gray,
        AlphaTrait::None,
        SampleFormat::F32,
        Depth::BITS_16,
    );
    mid.write_row(0, RowRef::F32(&[0.5])).unwrap();
    let out = magick_ops::depth(&mid, Depth::BITS_4).unwrap();
    assert_eq!(out.pixel(0, 0).unwrap().red, f64::from(8.0f32 / 15.0f32));
}

#[test]
fn depth_preserves_channels_alpha_and_metadata() {
    let mut input = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::Straight,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    // 4 channels (RGB + alpha), 2 pixels. 16_384 is not on the 8-bit lattice
    // and rounds to 64 * 257 = 16_448.
    input
        .write_row(
            0,
            RowRef::U16(&[0, 32_896, 65_535, 16_384, 257, 514, 771, 65_535]),
        )
        .unwrap();
    input
        .metadata_mut()
        .set_profile("icc", vec![1u8, 2, 3])
        .unwrap();
    input.metadata_mut().set_comment("keep me");
    input.header_mut().quality = 42;

    let out = magick_ops::depth(&input, Depth::BITS_8).unwrap();
    assert_eq!(out.channels(), 4);
    assert_eq!(out.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(out.metadata().comment(), Some("keep me"));
    assert_eq!(
        out.metadata().profile("icc").unwrap().data.as_ref(),
        &[1, 2, 3]
    );
    assert_eq!(out.header().quality, 42);
    let row = read_u16(&out, 2, 4);
    assert_eq!(row, [0, 32_896, 65_535, 16_448, 257, 514, 771, 65_535]);
    for sample in &row {
        assert_eq!(*sample % 257, 0);
    }
    out.validate().unwrap();
}

// ---------------------------------------------------------------------------
// strip
// ---------------------------------------------------------------------------

#[test]
fn strip_clears_profiles_and_properties_keeps_artifacts_and_pixels() {
    let mut input = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::Straight,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    let pixels = [1u16, 2, 3, 4, 5, 6, 7, 8];
    input.write_row(0, RowRef::U16(&pixels)).unwrap();
    input
        .metadata_mut()
        .set_profile("ICC", vec![0u8, 1, 255])
        .unwrap();
    input
        .metadata_mut()
        .set_profile("EXIF", vec![9u8, 8])
        .unwrap();
    input.metadata_mut().set_property("comment", "secret");
    input.metadata_mut().set_property("label", "label");
    input
        .metadata_mut()
        .set_artifact("png:compression-level", "9");
    input.header_mut().quality = 77;
    input.header_mut().magick = Some("PNG".to_string());

    let out = magick_ops::strip(&input);
    assert_eq!(out.metadata().profile_count(), 0);
    assert!(out.metadata().profile("icc").is_none());
    assert!(out.metadata().profile("exif").is_none());
    assert_eq!(out.metadata().properties().count(), 0);
    assert_eq!(out.metadata().comment(), None);
    assert_eq!(out.metadata().artifact("png:compression-level"), Some("9"));
    assert_eq!(out.header().quality, 77);
    assert_eq!(out.header().magick.as_deref(), Some("PNG"));
    assert_eq!(out.depth(), Depth::BITS_16);
    assert_eq!(out.colorspace(), Colorspace::SRGB);
    assert_eq!(out.alpha_trait(), AlphaTrait::Straight);
    assert_eq!(read_u16(&out, 2, 4), pixels);
    out.validate().unwrap();

    // Input untouched.
    assert_eq!(input.metadata().profile_count(), 2);
    assert_eq!(input.metadata().comment(), Some("secret"));
    assert_eq!(read_u16(&input, 2, 4), pixels);
}

// ---------------------------------------------------------------------------
// set_quality
// ---------------------------------------------------------------------------

#[test]
fn set_quality_bounds_accepted_and_out_of_range_rejected() {
    let mut input = make_image(
        2,
        1,
        Colorspace::SRGB,
        AlphaTrait::None,
        SampleFormat::U16,
        Depth::BITS_16,
    );
    let pixels = [10u16, 20, 30, 40, 50, 60];
    input.write_row(0, RowRef::U16(&pixels)).unwrap();
    input.metadata_mut().set_comment("keep");
    assert_eq!(input.header().quality, 0);

    for quality in [1u8, 50, 80, 100] {
        let out = magick_ops::set_quality(&input, quality).unwrap();
        assert_eq!(out.header().quality, quality);
        assert_eq!(out.metadata().comment(), Some("keep"));
        assert_eq!(read_u16(&out, 2, 3), pixels);
        out.validate().unwrap();
        // Input untouched.
        assert_eq!(input.header().quality, 0);
    }

    for bad in [0u8, 101, 255] {
        let err = magick_ops::set_quality(&input, bad).unwrap_err();
        assert!(
            matches!(&err, Error::InvalidOptionValue { option, value }
                if *option == "quality" && *value == bad.to_string()),
            "quality {bad} -> {err:?}"
        );
        assert_eq!(input.header().quality, 0);
    }
}

// ---------------------------------------------------------------------------
// guards (isolation / dependency boundaries)
// ---------------------------------------------------------------------------

#[test]
fn ops_public_signatures_receive_typed_values() {
    let _: fn(&Image, Colorspace) -> Result<Image, Error> = magick_ops::colorspace;
    let _: fn(&Image, Depth) -> Result<Image, Error> = magick_ops::depth;
    let _: fn(&Image) -> Image = magick_ops::strip;
    let _: fn(&Image, u8) -> Result<Image, Error> = magick_ops::set_quality;
}

/// Collects every TOML dependency table under which `needle` is declared,
/// parsed with `tomllib`: `dependencies`, `dev-dependencies`,
/// `build-dependencies` and `target.<t>.{...}`. Only exactly
/// `dev-dependencies` is tolerated by callers.
fn dependency_sections(manifest: &str, needle: &str) -> Vec<String> {
    // Parse the manifest with Python's `tomllib` instead of scanning text:
    // quoted keys, inline comments on headers, dotted keys and inline tables
    // must not be able to hide a `magick-coders` product dependency.
    const SCRIPT: &str = r#"
import sys, tomllib
needle, path = sys.argv[1], sys.argv[2]
with open(path, "rb") as fh:
    doc = tomllib.load(fh)
out = []
def add(label, table):
    if isinstance(table, dict) and needle in table:
        out.append(label)
add("dependencies", doc.get("dependencies", {}))
add("dev-dependencies", doc.get("dev-dependencies", {}))
add("build-dependencies", doc.get("build-dependencies", {}))
for target, table in (doc.get("target") or {}).items():
    if isinstance(table, dict):
        for kind in ("dependencies", "dev-dependencies", "build-dependencies"):
            add(f"target.{target}.{kind}", table.get(kind, {}))
sys.stdout.write("\n".join(out))
"#;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&(manifest, needle), &mut hasher);
    let path = std::env::temp_dir().join(format!(
        "magick-rs-ops-manifest-{}-{:x}.toml",
        std::process::id(),
        std::hash::Hasher::finish(&hasher)
    ));
    std::fs::write(&path, manifest).expect("write temp manifest");
    let output = std::process::Command::new("python3")
        .arg("-c")
        .arg(SCRIPT)
        .arg(needle)
        .arg(&path)
        .output()
        .expect("python3 with tomllib is required for the dependency guard");
    let _ = std::fs::remove_file(&path);
    assert!(
        output.status.success(),
        "tomllib failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("UTF-8 sections")
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn ops_crate_has_no_codec_or_harness_dependency() {
    let manifest = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
        .expect("read magick-ops Cargo.toml");
    assert!(manifest.contains("magick-core"));
    assert!(manifest.contains("thiserror"));
    // Task 9 fixture parity tests decode recorded PNG/JPEG through
    // `magick_coders::decode`; `magick-coders` is therefore allowed as a
    // *dev-dependency only*. The product dependency graph is unchanged
    // (`magick-core` + `thiserror`).
    let sections = dependency_sections(&manifest, "magick-coders");
    assert!(
        !sections.is_empty(),
        "magick-coders dev-dependency is required by the Task 9 parity vectors"
    );
    assert!(
        sections.iter().all(|s| s == "dev-dependencies"),
        "magick-ops must not depend on `magick-coders` outside [dev-dependencies], found in: {sections:?}"
    );
    for forbidden in [
        "magick-cli",
        "harness",
        "image",
        "zune-jpeg",
        "zune-image",
        "zune-png",
        "png",
        "turbojpeg",
        "anyhow",
    ] {
        if forbidden == "harness" {
            // `[[bench]] harness = false` is a cargo bench target setting,
            // not a dependency on the `magick-harness` crate.
            let references_harness = manifest.lines().any(|line| {
                let trimmed = line.trim();
                !trimmed.starts_with("harness") && trimmed.contains("harness")
            });
            assert!(
                !references_harness,
                "magick-ops Cargo.toml must not reference `harness`"
            );
            continue;
        }
        assert!(
            !manifest.contains(forbidden),
            "magick-ops Cargo.toml must not reference `{forbidden}`"
        );
    }
}

#[test]
fn dependency_section_scanner_rejects_non_dev_sections() {
    let ok = "[dependencies]\nmagick-core = { path = \"../magick-core\" }\n\n\
              [dev-dependencies]\nmagick-coders = { path = \"../magick-coders\" }\n";
    assert_eq!(
        dependency_sections(ok, "magick-coders"),
        vec!["dev-dependencies".to_string()]
    );
    for bad in [
        "[dependencies]\nmagick-coders = { path = \"../magick-coders\" }\n",
        "[build-dependencies]\nmagick-coders = { path = \"../magick-coders\" }\n",
        "[target.'cfg(unix)'.dependencies]\nmagick-coders = { path = \"../magick-coders\" }\n",
        "[dependencies.magick-coders]\npath = \"../magick-coders\"\n",
        "[dependencies]\n\"magick-coders\" = { path = \"../magick-coders\" }\n",
        "[dev-dependencies]\nx = \"1\"\n[dependencies] # product\nmagick-coders = { path = \"../magick-coders\" }\n",
        "dependencies.magick-coders = { path = \"../magick-coders\" }\n",
    ] {
        let sections = dependency_sections(bad, "magick-coders");
        assert!(!sections.is_empty(), "not detected: {bad}");
        assert!(
            sections.iter().any(|s| s != "dev-dependencies"),
            "non-dev section must be rejected: {sections:?} for {bad}"
        );
    }
}
