//! Integration tests for the public magick-core image model (Task 3).
//!
//! Exercise the crate-root re-exports exactly as downstream crates
//! (`magick-coders`, `magick-ops`, `magick-cli`) will use them.

use std::error::Error as StdError;

use magick_core::{
    CachePolicy, Compression, Depth, DisposeOp, Error, Geometry, Image, ImageClass, ImageHeader,
    Limits, Metadata, Orientation, Pixel, ProfileName, RenderingIntent, RowMut, RowRef,
    SampleFormat, Sequence, Storage,
};

fn assert_std_error<E: StdError + Send + Sync + 'static>() {}

fn rgb_image(width: u32, height: u32, fmt: SampleFormat) -> Image {
    let depth = match fmt {
        SampleFormat::U8 => Depth::BITS_8,
        _ => Depth::BITS_16,
    };
    Image::new(
        Geometry::new(width, height).unwrap(),
        magick_core::Colorspace::SRGB,
        magick_core::AlphaTrait::Straight,
        fmt,
        depth,
        &Limits::default(),
    )
    .unwrap()
}

#[test]
fn public_reexports_and_error_traits() {
    assert_std_error::<Error>();
    let err = Error::InvalidDimensions {
        width: 0,
        height: 0,
    };
    assert!(err.to_string().contains("invalid dimensions"));
    let boxed: Box<dyn StdError> = Box::new(err);
    assert!(boxed.to_string().contains("0x0"));

    let err = Error::AllocationLimitExceeded {
        required_bytes: 100,
        limit_bytes: 10,
    };
    assert!(err.to_string().contains("100"));
    assert!(err.to_string().contains("10"));

    let io_err = Error::CacheIo {
        path: None,
        source: std::io::Error::other("disk full"),
    };
    assert!(io_err.to_string().contains("disk full"));
    assert!(io_err.source().is_some());

    assert_eq!(CachePolicy::default(), CachePolicy::Memory);
    assert_eq!(Orientation::default(), Orientation::Undefined);
    assert_eq!(DisposeOp::default(), DisposeOp::Undefined);
    assert_eq!(Compression::default(), Compression::Undefined);
    assert_eq!(RenderingIntent::default(), RenderingIntent::Undefined);
    assert_eq!(ImageClass::default(), ImageClass::Direct);
}

#[test]
fn image_new_set_header_metadata_and_rows() {
    let mut image = rgb_image(17, 13, SampleFormat::U16);
    assert_eq!(image.width(), 17);
    assert_eq!(image.height(), 13);
    assert_eq!(image.columns(), 17);
    assert_eq!(image.rows(), 13);
    assert_eq!(image.format(), SampleFormat::U16);
    assert_eq!(image.depth(), Depth::BITS_16);
    assert_eq!(image.colorspace(), magick_core::Colorspace::SRGB);
    assert_eq!(image.alpha_trait(), magick_core::AlphaTrait::Straight);

    // Public header fields are mutated through header_mut().
    image.header_mut().magick = Some("PNG".to_string());
    image.header_mut().filename = Some("input.png".to_string());
    image.header_mut().quality = 80;
    image.header_mut().scene = 2;
    image.header_mut().delay = 10;
    image.header_mut().ticks_per_second = Some(100);
    image.header_mut().orientation = Orientation::TopLeft;
    assert_eq!(image.header().magick.as_deref(), Some("PNG"));
    assert_eq!(image.header().quality, 80);

    image
        .metadata_mut()
        .set_profile("ICC", vec![0u8, 1, 255])
        .unwrap();
    image.metadata_mut().set_property("comment", "hello");
    image
        .metadata_mut()
        .set_artifact("png:compression-level", "9");
    assert_eq!(image.metadata().comment(), Some("hello"));
    assert_eq!(
        image.metadata().profile("icc").unwrap().name,
        ProfileName::new("icc").unwrap()
    );

    // Row write/read with the exact typed API.
    let row: Vec<u16> = (0..17 * 4).map(|i| (i as u16) * 257).collect();
    image.write_row(0, RowRef::U16(&row)).unwrap();
    let mut out = vec![0u16; 17 * 4];
    image.read_row(0, &mut RowMut::U16(&mut out)).unwrap();
    assert_eq!(out, row);
    image.validate().unwrap();

    // Header construction is public for from_storage.
    let header = ImageHeader::new(
        Geometry::new(2, 2).unwrap(),
        magick_core::Colorspace::Gray,
        magick_core::AlphaTrait::None,
        SampleFormat::U8,
        Depth::BITS_8,
    )
    .unwrap();
    let storage = Storage::U8(
        magick_core::Cache::new_memory(
            magick_core::PixelGeometry {
                width: 2,
                height: 2,
                channels: 1,
            },
            0u8,
        )
        .unwrap(),
    );
    let rebuilt = Image::from_storage(header, storage, &Limits::default()).unwrap();
    assert_eq!(rebuilt.channels(), 1);
    rebuilt.validate().unwrap();
}

#[test]
fn pixel_roundtrip_and_cow_clone_through_public_api() {
    let mut a = rgb_image(2, 1, SampleFormat::F32);
    let pixel = Pixel {
        colorspace: magick_core::Colorspace::SRGB,
        alpha_trait: magick_core::AlphaTrait::Straight,
        red: 0.25,
        green: 0.5,
        blue: 0.75,
        black: 0.0,
        alpha: 1.0,
        index: 0.0,
    };
    a.set_pixel(0, 0, &pixel).unwrap();
    let b = a.clone();
    assert_eq!(b.pixel(0, 0).unwrap(), pixel);
    a.set_pixel(0, 0, &Pixel { red: 1.0, ..pixel }).unwrap();
    assert_eq!(b.pixel(0, 0).unwrap().red, 0.25);
    assert_eq!(a.pixel(0, 0).unwrap().red, 1.0);

    let mut seq = Sequence::from_frames(vec![a, b]).unwrap();
    assert_eq!(seq.len(), 2);
    seq.set_loop(3);
    assert_eq!(seq.frame(0).unwrap().header().iterations, 3);
    assert_eq!(seq.frame(1).unwrap().header().iterations, 3);
    assert_eq!(seq.delay_millis(0), Some(0.0));
    seq.set_delay_millis(0, 50.0);
    assert_eq!(seq.frame(0).unwrap().header().delay, 5);
    assert_eq!(seq.delay_millis(0), Some(50.0));
}

#[test]
fn metadata_is_standalone_constructible() {
    let mut metadata = Metadata::default();
    metadata
        .set_profile("EXIF", vec![0x00, 0xFF, 0x00])
        .unwrap();
    metadata.set_comment("comment body");
    metadata.set_artifact("delegate:bimodal", "true");
    metadata.strip();
    assert!(metadata.profile("exif").is_none());
    assert_eq!(metadata.comment(), None);
    assert!(metadata.artifact("delegate:bimodal").is_some());
}
