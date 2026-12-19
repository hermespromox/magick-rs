//! Golden JSON and fuzz-byte contracts of the extracted `magick-canonical`
//! DTO, exercised through the unchanged `magick_harness::raster` re-exports.

use magick_harness::raster::*;

#[test]
fn golden_raster_json_is_frozen() {
    let raster = Raster {
        width: 1,
        height: 1,
        colorspace: Colorspace::RGB,
        storage: SampleStorage::U8(vec![1, 2, 3]),
    };
    let json = serde_json::to_string(&raster).unwrap();
    assert_eq!(
        json,
        r#"{"width":1,"height":1,"colorspace":"rgb","storage":{"type":"u8","samples":[1,2,3]}}"#
    );
    let decoded: Raster = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, raster);
}

#[test]
fn colorspace_and_storage_json_tags_are_frozen() {
    assert_eq!(
        serde_json::to_string(&Colorspace::Gray).unwrap(),
        "\"gray\""
    );
    assert_eq!(
        serde_json::to_string(&Colorspace::GrayAlpha).unwrap(),
        "\"gray_alpha\""
    );
    assert_eq!(
        serde_json::to_string(&Colorspace::RGBA).unwrap(),
        "\"rgba\""
    );
    assert_eq!(
        serde_json::to_string(&Colorspace::CMYK).unwrap(),
        "\"cmyk\""
    );
    assert_eq!(
        serde_json::to_string(&Colorspace::CMYKA).unwrap(),
        "\"cmyka\""
    );
    assert_eq!(
        serde_json::to_string(&Colorspace::Unknown).unwrap(),
        "\"unknown\""
    );
    assert_eq!(
        serde_json::to_string(&SampleStorage::U16(vec![1, 2])).unwrap(),
        r#"{"type":"u16","samples":[1,2]}"#
    );
    assert_eq!(
        serde_json::to_string(&SampleStorage::F32(vec![1.5])).unwrap(),
        r#"{"type":"f32","samples":[1.5]}"#
    );
}

#[test]
fn from_fuzz_bytes_contract_preserved() {
    // Empty input -> Gray U8 width 0, height 1.
    let empty = Raster::from_fuzz_bytes(&[]);
    assert_eq!(empty.width, 0);
    assert_eq!(empty.height, 1);
    assert_eq!(empty.colorspace, Colorspace::Gray);
    assert_eq!(empty.storage, SampleStorage::U8(vec![]));

    // Selector 1 -> U16 LE; colorspace byte 0 -> Gray; width = samples.
    let u16_raster = Raster::from_fuzz_bytes(&[1, 0, 1, 0, 2, 0, 3, 0, 99]);
    assert_eq!(u16_raster.colorspace, Colorspace::Gray);
    assert_eq!(u16_raster.width, 3);
    assert_eq!(u16_raster.storage, SampleStorage::U16(vec![1, 2, 3]));

    // Selector 2 -> F32 LE; trailing partial sample ignored.
    let f32_raster = Raster::from_fuzz_bytes(&[2, 2, 0, 0, 128, 63, 0, 0, 0, 64, 7, 8]);
    assert_eq!(f32_raster.colorspace, Colorspace::RGB);
    assert_eq!(f32_raster.storage, SampleStorage::F32(vec![1.0, 2.0]));
    assert_eq!(f32_raster.width, 0);

    // Colorspace selector modulo 7; 7 -> Gray.
    assert_eq!(
        Raster::from_fuzz_bytes(&[0, 6]).colorspace,
        Colorspace::Unknown
    );
    assert_eq!(
        Raster::from_fuzz_bytes(&[0, 7]).colorspace,
        Colorspace::Gray
    );
    // Storage selector modulo 3; 3 -> U8.
    assert_eq!(
        Raster::from_fuzz_bytes(&[3, 2, 4, 5, 6]).storage,
        SampleStorage::U8(vec![4, 5, 6])
    );
    assert_eq!(Raster::from_fuzz_bytes(&[]).shape().width, 0);
}
