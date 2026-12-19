use magick_canonical::{CanonicalColorspace, Raster, SampleStorage};
use magick_core::{
    check_canonical_size, quantize, AlphaTrait, CanonicalOptions, Colorspace, Depth, Error,
    Geometry, Image, Limits, RowMut, RowRef, SampleFormat, Sequence,
};

fn depth_for(format: SampleFormat) -> Depth {
    match format {
        SampleFormat::U8 => Depth::BITS_8,
        SampleFormat::U16 | SampleFormat::F32 => Depth::BITS_16,
        _ => unreachable!("test only uses U8/U16/F32"),
    }
}

fn new_image(
    width: u32,
    height: u32,
    colorspace: Colorspace,
    alpha: AlphaTrait,
    format: SampleFormat,
) -> Image {
    Image::new(
        Geometry::new(width, height).unwrap(),
        colorspace,
        alpha,
        format,
        depth_for(format),
        &Limits::default(),
    )
    .unwrap()
}

fn write_row_u8(image: &mut Image, y: u32, row: &[u8]) {
    image.write_row(y, RowRef::U8(row)).unwrap();
}

fn write_row_u16(image: &mut Image, y: u32, row: &[u16]) {
    image.write_row(y, RowRef::U16(row)).unwrap();
}

fn write_row_f32(image: &mut Image, y: u32, row: &[f32]) {
    image.write_row(y, RowRef::F32(row)).unwrap();
}

fn read_row_f32(image: &Image, y: u32) -> Vec<f32> {
    let mut row = vec![0.0f32; image.width() as usize * image.channels()];
    let mut out = RowMut::F32(&mut row);
    image.read_row(y, &mut out).unwrap();
    row
}

fn read_row_u8(image: &Image, y: u32) -> Vec<u8> {
    let mut row = vec![0u8; image.width() as usize * image.channels()];
    let mut out = RowMut::U8(&mut row);
    image.read_row(y, &mut out).unwrap();
    row
}

fn read_row_u16(image: &Image, y: u32) -> Vec<u16> {
    let mut row = vec![0u16; image.width() as usize * image.channels()];
    let mut out = RowMut::U16(&mut row);
    image.read_row(y, &mut out).unwrap();
    row
}

#[test]
fn layout_mapping_all_colorspaces_and_alpha() {
    let cases = [
        (
            Colorspace::Gray,
            AlphaTrait::None,
            CanonicalColorspace::Gray,
        ),
        (
            Colorspace::Gray,
            AlphaTrait::Straight,
            CanonicalColorspace::GrayAlpha,
        ),
        (
            Colorspace::LinearGray,
            AlphaTrait::None,
            CanonicalColorspace::Gray,
        ),
        (
            Colorspace::LinearGray,
            AlphaTrait::Straight,
            CanonicalColorspace::GrayAlpha,
        ),
        (Colorspace::SRGB, AlphaTrait::None, CanonicalColorspace::RGB),
        (
            Colorspace::SRGB,
            AlphaTrait::Straight,
            CanonicalColorspace::RGBA,
        ),
        (Colorspace::RGB, AlphaTrait::None, CanonicalColorspace::RGB),
        (
            Colorspace::RGB,
            AlphaTrait::Straight,
            CanonicalColorspace::RGBA,
        ),
        (
            Colorspace::CMYK,
            AlphaTrait::None,
            CanonicalColorspace::CMYK,
        ),
        (
            Colorspace::CMYK,
            AlphaTrait::Straight,
            CanonicalColorspace::CMYKA,
        ),
    ];
    for (colorspace, alpha, expected) in cases {
        let mut image = new_image(2, 1, colorspace, alpha, SampleFormat::U8);
        let channels = image.channels();
        let row: Vec<u8> = (0..2 * channels).map(|i| (i * 17 + 5) as u8).collect();
        write_row_u8(&mut image, 0, &row);
        let raster = image.to_canonical().unwrap();
        assert_eq!(raster.width, 2);
        assert_eq!(raster.height, 1);
        assert_eq!(raster.colorspace, expected, "{colorspace:?}/{alpha:?}");
        assert_eq!(raster.channels() as usize, channels);
        assert_eq!(raster.storage, SampleStorage::U8(row));
    }

    // Premultiplied maps to the same alpha-bearing layout (kept as-is with
    // `alpha: Some(Premultiplied)` so raw layout mapping is observable).
    for (colorspace, alpha, expected) in [
        (
            Colorspace::Gray,
            AlphaTrait::Premultiplied,
            CanonicalColorspace::GrayAlpha,
        ),
        (
            Colorspace::SRGB,
            AlphaTrait::Premultiplied,
            CanonicalColorspace::RGBA,
        ),
        (
            Colorspace::CMYK,
            AlphaTrait::Premultiplied,
            CanonicalColorspace::CMYKA,
        ),
    ] {
        let mut image = new_image(1, 1, colorspace, alpha, SampleFormat::U8);
        let channels = image.channels();
        let row: Vec<u8> = (0..channels).map(|i| (i * 20 + 10) as u8).collect();
        write_row_u8(&mut image, 0, &row);
        let opts = CanonicalOptions {
            alpha: Some(AlphaTrait::Premultiplied),
            ..CanonicalOptions::default()
        };
        let raster = image.to_canonical_with(&opts).unwrap();
        assert_eq!(raster.colorspace, expected, "{colorspace:?}/{alpha:?}");
    }
}

#[test]
fn premultiplied_is_disassociated_by_default() {
    // F32 RGBA premultiplied: colour 0.25 with alpha 0.5 implies straight 0.5;
    // 0.5 implies 1.0; 0 with alpha 0 stays 0.
    let mut image = new_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::Premultiplied,
        SampleFormat::F32,
    );
    write_row_f32(&mut image, 0, &[0.25, 0.5, 0.0, 0.5]);
    let raster = image.to_canonical().unwrap();
    assert_eq!(raster.colorspace, CanonicalColorspace::RGBA);
    match raster.storage {
        SampleStorage::F32(v) => assert_eq!(v, vec![0.5, 1.0, 0.0, 0.5]),
        other => panic!("expected F32, got {other:?}"),
    }

    // Explicit `alpha: Some(Premultiplied)` keeps associated samples.
    let opts = CanonicalOptions {
        alpha: Some(AlphaTrait::Premultiplied),
        ..CanonicalOptions::default()
    };
    let raster = image.to_canonical_with(&opts).unwrap();
    match raster.storage {
        SampleStorage::F32(v) => assert_eq!(v, vec![0.25, 0.5, 0.0, 0.5]),
        other => panic!("expected F32, got {other:?}"),
    }

    // U8 premultiplied disassociation rounds through quantize:
    // 64/128 = 0.5 -> 128; 255/128 > 1 clamps to 255; alpha 128 kept.
    let mut image = new_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::Premultiplied,
        SampleFormat::U8,
    );
    write_row_u8(&mut image, 0, &[64, 255, 0, 128]);
    let raster = image.to_canonical().unwrap();
    assert_eq!(raster.storage, SampleStorage::U8(vec![128, 255, 0, 128]));

    // alpha == 0 -> colour 0 (never divides by zero).
    let mut image = new_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::Premultiplied,
        SampleFormat::F32,
    );
    write_row_f32(&mut image, 0, &[0.5, 0.5, 0.5, 0.0]);
    let raster = image.to_canonical().unwrap();
    match raster.storage {
        SampleStorage::F32(v) => assert_eq!(v, vec![0.0, 0.0, 0.0, 0.0]),
        other => panic!("expected F32, got {other:?}"),
    }
}

#[test]
fn straight_can_be_associated_and_alpha_dropped_via_options() {
    let mut image = new_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::Straight,
        SampleFormat::F32,
    );
    write_row_f32(&mut image, 0, &[0.5, 1.0, 0.0, 0.5]);
    let opts = CanonicalOptions {
        alpha: Some(AlphaTrait::Premultiplied),
        ..CanonicalOptions::default()
    };
    let raster = image.to_canonical_with(&opts).unwrap();
    match raster.storage {
        SampleStorage::F32(v) => assert_eq!(v, vec![0.25, 0.5, 0.0, 0.5]),
        other => panic!("expected F32, got {other:?}"),
    }

    // `alpha: Some(None)` drops the alpha channel -> RGB layout.
    let opts = CanonicalOptions {
        alpha: Some(AlphaTrait::None),
        ..CanonicalOptions::default()
    };
    let raster = image.to_canonical_with(&opts).unwrap();
    assert_eq!(raster.colorspace, CanonicalColorspace::RGB);
    assert_eq!(raster.storage, SampleStorage::F32(vec![0.5, 1.0, 0.0]));
}

#[test]
fn f32_identity_preserves_exact_bits() {
    let nan_bits: u32 = 0x7fc0_1234;
    let neg_zero_bits: u32 = 0x8000_0000;
    let input = [
        2.5,
        f32::from_bits(neg_zero_bits),
        f32::from_bits(nan_bits),
        f32::INFINITY,
        f32::NEG_INFINITY,
        -1.25,
    ];
    let expected_bits: Vec<u32> = input.iter().map(|v| v.to_bits()).collect();

    let mut image = new_image(2, 1, Colorspace::RGB, AlphaTrait::None, SampleFormat::F32);
    write_row_f32(&mut image, 0, &input);
    let raster = image.to_canonical().unwrap();
    assert_eq!(raster.colorspace, CanonicalColorspace::RGB);
    let SampleStorage::F32(out) = &raster.storage else {
        panic!("expected F32 storage");
    };
    let got_bits: Vec<u32> = out.iter().map(|v| v.to_bits()).collect();
    assert_eq!(got_bits, expected_bits);
    // Sanity: -0.0 sign and NaN payload are observable.
    assert!(out[1].is_sign_negative() && out[1] == 0.0);
    assert!(out[2].is_nan() && out[2].to_bits() == nan_bits);

    // Reverse direction: from_canonical same-format copy is also bit-exact.
    let rebuilt = Image::from_canonical(&raster, SampleFormat::F32, Depth::BITS_16).unwrap();
    let row = read_row_f32(&rebuilt, 0);
    let rebuilt_bits: Vec<u32> = row.iter().map(|v| v.to_bits()).collect();
    assert_eq!(rebuilt_bits, expected_bits);
    assert_eq!(rebuilt.alpha_trait(), AlphaTrait::None);
    assert_eq!(rebuilt.colorspace(), Colorspace::SRGB);

    // Premultiplied + `Some(Premultiplied)` takes the raw path too.
    let mut premult = new_image(
        1,
        1,
        Colorspace::SRGB,
        AlphaTrait::Premultiplied,
        SampleFormat::F32,
    );
    let rgba_bits = [
        f32::from_bits(neg_zero_bits),
        f32::from_bits(nan_bits),
        f32::from_bits(0x7f80_0001),
        f32::INFINITY,
    ];
    write_row_f32(&mut premult, 0, &rgba_bits);
    let opts = CanonicalOptions {
        alpha: Some(AlphaTrait::Premultiplied),
        ..CanonicalOptions::default()
    };
    let raster = premult.to_canonical_with(&opts).unwrap();
    let SampleStorage::F32(out) = raster.storage else {
        panic!("expected F32 storage");
    };
    let got: Vec<u32> = out.iter().map(|v| v.to_bits()).collect();
    let want: Vec<u32> = rgba_bits.iter().map(|v| v.to_bits()).collect();
    assert_eq!(got, want);
}

#[test]
fn explicit_format_conversion_uses_quantize() {
    // No hidden conversion when `format: None`.
    let mut image = new_image(2, 1, Colorspace::RGB, AlphaTrait::None, SampleFormat::U8);
    let u8_row = [0u8, 1, 128, 255, 64, 200];
    write_row_u8(&mut image, 0, &u8_row);
    let raster = image.to_canonical().unwrap();
    assert_eq!(raster.storage, SampleStorage::U8(u8_row.to_vec()));

    // U8 -> U16: exact *257.
    let opts = CanonicalOptions {
        format: Some(SampleFormat::U16),
        ..CanonicalOptions::default()
    };
    let raster = image.to_canonical_with(&opts).unwrap();
    let expected_u16: Vec<u16> = u8_row.iter().map(|&v| quantize::u8_to_u16(v)).collect();
    assert_eq!(expected_u16, vec![0, 257, 32896, 65535, 16448, 51400]);
    assert_eq!(raster.storage, SampleStorage::U16(expected_u16));

    // Exhaustive U8 -> U16: every 8-bit value scales to exactly v * 257.
    let mut all_u8 = new_image(256, 1, Colorspace::Gray, AlphaTrait::None, SampleFormat::U8);
    let full_row: Vec<u8> = (0..=255u8).collect();
    write_row_u8(&mut all_u8, 0, &full_row);
    let raster = all_u8.to_canonical_with(&opts).unwrap();
    let all_expected: Vec<u16> = full_row.iter().map(|&v| quantize::u8_to_u16(v)).collect();
    assert_eq!(raster.storage, SampleStorage::U16(all_expected));

    // U8 -> F32: normalised unclamped cast.
    let opts = CanonicalOptions {
        format: Some(SampleFormat::F32),
        ..CanonicalOptions::default()
    };
    let raster = image.to_canonical_with(&opts).unwrap();
    let expected_f32: Vec<f32> = u8_row
        .iter()
        .map(|&v| (f64::from(v) / 255.0) as f32)
        .collect();
    assert_eq!(raster.storage, SampleStorage::F32(expected_f32));

    // U16 -> U8 uses the IM `ScaleQuantumToChar` rule.
    let mut image16 = new_image(6, 1, Colorspace::Gray, AlphaTrait::None, SampleFormat::U16);
    let u16_row = [0u16, 257, 32896, 65535, 128, 129];
    write_row_u16(&mut image16, 0, &u16_row);
    let opts = CanonicalOptions {
        format: Some(SampleFormat::U8),
        ..CanonicalOptions::default()
    };
    let raster = image16.to_canonical_with(&opts).unwrap();
    let expected_u8: Vec<u8> = u16_row.iter().map(|&v| quantize::u16_to_u8(v)).collect();
    assert_eq!(raster.storage, SampleStorage::U8(expected_u8));

    // F32 -> U8 / U16 clamp, NaN -> 0, round half away.
    let mut image_f = new_image(2, 1, Colorspace::RGB, AlphaTrait::None, SampleFormat::F32);
    write_row_f32(&mut image_f, 0, &[2.0, f32::NAN, 0.5, -1.0, 1.0, 0.25]);
    let opts = CanonicalOptions {
        format: Some(SampleFormat::U8),
        ..CanonicalOptions::default()
    };
    let raster = image_f.to_canonical_with(&opts).unwrap();
    assert_eq!(
        raster.storage,
        SampleStorage::U8(vec![255, 0, 128, 0, 255, 64])
    );
    let opts = CanonicalOptions {
        format: Some(SampleFormat::U16),
        ..CanonicalOptions::default()
    };
    let raster = image_f.to_canonical_with(&opts).unwrap();
    assert_eq!(
        raster.storage,
        SampleStorage::U16(vec![65535, 0, 32768, 0, 65535, 16384])
    );
}

#[test]
fn roundtrip_from_canonical_all_formats_and_layouts() {
    let layouts = [
        (Colorspace::Gray, AlphaTrait::None),
        (Colorspace::Gray, AlphaTrait::Straight),
        (Colorspace::SRGB, AlphaTrait::None),
        (Colorspace::SRGB, AlphaTrait::Straight),
        (Colorspace::CMYK, AlphaTrait::None),
        (Colorspace::CMYK, AlphaTrait::Straight),
    ];
    for format in [SampleFormat::U8, SampleFormat::U16, SampleFormat::F32] {
        for (colorspace, alpha) in layouts {
            let mut image = new_image(2, 2, colorspace, alpha, format);
            let channels = image.channels();
            for y in 0..2u32 {
                let offset = (y as usize) * 2 * channels;
                match format {
                    SampleFormat::U8 => {
                        let row: Vec<u8> = (0..2 * channels)
                            .map(|i| ((offset + i) * 23 + 7) as u8)
                            .collect();
                        write_row_u8(&mut image, y, &row);
                    }
                    SampleFormat::U16 => {
                        let row: Vec<u16> = (0..2 * channels)
                            .map(|i| (((offset + i) * 997 + 31) % 65536) as u16)
                            .collect();
                        write_row_u16(&mut image, y, &row);
                    }
                    SampleFormat::F32 => {
                        let row: Vec<f32> = (0..2 * channels)
                            .map(|i| ((offset + i) as f32 + 1.0) / 31.0)
                            .collect();
                        write_row_f32(&mut image, y, &row);
                    }
                    _ => unreachable!("test only uses U8/U16/F32"),
                }
            }
            let raster = image.to_canonical().unwrap();
            let rebuilt = Image::from_canonical(&raster, format, depth_for(format)).unwrap();
            assert_eq!(rebuilt.format(), format);
            assert_eq!(rebuilt.colorspace(), colorspace);
            assert_eq!(rebuilt.alpha_trait(), alpha);
            assert_eq!(rebuilt.width(), 2);
            assert_eq!(rebuilt.height(), 2);
            let roundtrip = rebuilt.to_canonical().unwrap();
            assert_eq!(roundtrip, raster, "{format:?} {colorspace:?}/{alpha:?}");

            // Spot-check raw rows to guard against a symmetric bug.
            match format {
                SampleFormat::U8 => assert_eq!(read_row_u8(&rebuilt, 1), read_row_u8(&image, 1)),
                SampleFormat::U16 => {
                    assert_eq!(read_row_u16(&rebuilt, 1), read_row_u16(&image, 1))
                }
                SampleFormat::F32 => {
                    let a = read_row_f32(&rebuilt, 1);
                    let b = read_row_f32(&image, 1);
                    for (x, y) in a.iter().zip(b.iter()) {
                        assert_eq!(x.to_bits(), y.to_bits());
                    }
                }
                _ => unreachable!("test only uses U8/U16/F32"),
            }
        }
    }
}

#[test]
fn sequence_to_canonical_one_raster_per_frame() {
    let mut first = new_image(2, 1, Colorspace::SRGB, AlphaTrait::None, SampleFormat::U8);
    write_row_u8(&mut first, 0, &[1, 2, 3, 4, 5, 6]);
    let mut second = new_image(
        1,
        1,
        Colorspace::Gray,
        AlphaTrait::Straight,
        SampleFormat::U8,
    );
    write_row_u8(&mut second, 0, &[200, 100]);
    let expected = vec![
        first.to_canonical().unwrap(),
        second.to_canonical().unwrap(),
    ];

    let sequence = Sequence::from_frames(vec![first, second]).unwrap();
    let rasters = sequence.to_canonical().unwrap();
    assert_eq!(rasters.len(), 2);
    assert_eq!(rasters, expected);

    let empty = Sequence::default();
    assert!(matches!(
        empty.to_canonical().unwrap_err(),
        Error::SequenceEmpty
    ));
}

#[test]
fn check_canonical_size_guard() {
    assert_eq!(check_canonical_size(100, 100, 3, 1).unwrap(), 30_000);
    // Exactly 256 MiB (16384 x 4096 x RGBA x U8) is accepted.
    assert_eq!(
        check_canonical_size(16_384, 4_096, 4, 1).unwrap(),
        268_435_456
    );
    // One row more exceeds the limit.
    assert!(matches!(
        check_canonical_size(16_384, 4_097, 4, 1).unwrap_err(),
        Error::ImageTooLargeForCanonical { required } if required == 16_384 * 4_097 * 4
    ));
    // 16384 x 16384 RGBA F32 = 4 GiB.
    assert!(matches!(
        check_canonical_size(16_384, 16_384, 4, 4).unwrap_err(),
        Error::ImageTooLargeForCanonical { required } if required == 4_294_967_296
    ));
    // Arithmetic overflow reports u64::MAX.
    assert!(matches!(
        check_canonical_size(u32::MAX, u32::MAX, 5, 4).unwrap_err(),
        Error::ImageTooLargeForCanonical { required: u64::MAX }
    ));
}

#[test]
fn from_canonical_errors() {
    // Unknown canonical layout.
    let unknown = Raster {
        width: 1,
        height: 1,
        colorspace: CanonicalColorspace::Unknown,
        storage: SampleStorage::U8(vec![]),
    };
    assert!(matches!(
        Image::from_canonical(&unknown, SampleFormat::U8, Depth::BITS_8).unwrap_err(),
        Error::UnsupportedLayout
    ));

    // Zero dimensions from fuzz raster.
    let empty = Raster::from_fuzz_bytes(&[]);
    assert_eq!(empty.width, 0);
    assert!(matches!(
        Image::from_canonical(&empty, SampleFormat::U8, Depth::BITS_8).unwrap_err(),
        Error::InvalidDimensions {
            width: 0,
            height: 1
        }
    ));

    // Sample count mismatch (désajustement de canaux).
    let short = Raster {
        width: 2,
        height: 1,
        colorspace: CanonicalColorspace::RGB,
        storage: SampleStorage::U8(vec![1, 2, 3]),
    };
    assert!(matches!(
        Image::from_canonical(&short, SampleFormat::U8, Depth::BITS_8).unwrap_err(),
        Error::ChannelLayoutMismatch {
            expected: 6,
            actual: 3
        }
    ));

    // Depth beyond sample format.
    let gray = Raster {
        width: 1,
        height: 1,
        colorspace: CanonicalColorspace::Gray,
        storage: SampleStorage::U8(vec![7]),
    };
    assert!(matches!(
        Image::from_canonical(&gray, SampleFormat::U8, Depth::BITS_16).unwrap_err(),
        Error::DepthExceedsFormat {
            depth: 16,
            format: SampleFormat::U8
        }
    ));
}
