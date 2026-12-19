//! ImageMagick-exact `-resize` for the Q16 path (spec §4.10, plan Task 9).
//!
//! The algorithm is a clean reimplementation of the behaviour documented in
//! the resize spike: separable Mitchell / Lanczos filtering with f64 weights
//! and accumulations, IM's exact edge window truncation and density
//! renormalisation, alpha-weighted colour channels, a separate plain-weighted
//! alpha channel, and one u16 `ClampToQuantum` quantisation per pass.
//!
//! No ImageMagick source code is copied; only observed behaviour, constants
//! and formulas from the spike/plan are reproduced.
//!
//! Known limitation (`PseudoClass`): IM selects Mitchell for palette images
//! even without alpha; Phase 2 decoders expand palettes to `Direct` storage,
//! so only `ImageClass::Pseudo` images (not produced by Phase 2 decoders)
//! trigger that branch here. No gate fixture is affected (see spec §4.10,
//! §11); the gap is handled in the P2 sub-lot (`ImageClass::Pseudo`).
//!
//! Known limitation (`Premultiplied` alpha): the colour pass implements the
//! straight-alpha formula `Σ(w·a·v)/Σ(w·a)` and would return a wrongly
//! labelled `Premultiplied` image. Phase 2 therefore rejects
//! `AlphaTrait::Premultiplied` inputs with
//! [`Error::UnsupportedOperation`] before reading/filtering any pixel
//! (identity resize still returns a faithful clone); premultiplied filtering
//! is handled in a later lot. `AlphaTrait::Straight` and `AlphaTrait::None`
//! are supported unchanged.

use magick_core::{
    quantize, AlphaTrait, Error, Geometry, Image, ImageClass, PixelChannel, ResizeGeometry, RowMut,
    RowRef, SampleFormat,
};

/// IM `MagickEpsilon` used by the resize arithmetic.
const EPS: f64 = 1.0e-12;
/// Q16 quantum range as f64.
const QUANTUM_RANGE: f64 = 65_535.0;
/// Reciprocal of the quantum range (`1/65535`).
const QSCALE: f64 = 1.0 / QUANTUM_RANGE;
/// IM `CachePenaltyFactor`: row/column pass order threshold.
const CACHE_PENALTY_FACTOR: f64 = 1.15;

/// IM `MagickSafeReciprocal`.
fn safe_reciprocal(x: f64) -> f64 {
    let sign = if x < 0.0 { -1.0 } else { 1.0 };
    if sign * x < EPS {
        sign / EPS
    } else {
        1.0 / x
    }
}

/// IM `ClampToQuantum` for Q16 non-HDRI: NaN/≤0 → 0, ≥65535 → 65535,
/// otherwise truncation of `q + 0.5`.
pub(crate) fn clamp_to_quantum(q: f64) -> u16 {
    if q.is_nan() || q <= 0.0 {
        0
    } else if q >= QUANTUM_RANGE {
        65_535
    } else {
        (q + 0.5) as u16
    }
}

/// `SincFast` (Q16 branch of IM `resize.c`).
fn sinc_fast(x: f64) -> f64 {
    if x > 4.0 {
        let a = std::f64::consts::PI * x;
        return a.sin() / a;
    }
    // Exact decimal constants from the spike/plan (kept verbatim for
    // provenance; each parses to the nearest f64).
    #[allow(clippy::excessive_precision)]
    const C: [f64; 10] = [
        0.173611107357320220183368594093166520811e-2,
        -0.384240921114946632192116762889211361285e-3,
        0.394201182359318128221229891724947048771e-4,
        -0.250963301609117217660068889165550534856e-5,
        0.111902032818095784414237782071368805120e-6,
        -0.372895101408779549368465614321137048875e-8,
        0.957694196677572570319816780188718518330e-10,
        -0.187208577776590710853865174371617338991e-11,
        0.253524321426864752676094495396308636823e-13,
        -0.177084805010701112639035485248501049364e-15,
    ];
    let xx = x * x;
    let mut p = C[9];
    for k in (0..9).rev() {
        p = C[k] + xx * p;
    }
    (xx - 1.0) * (xx - 4.0) * (xx - 9.0) * (xx - 16.0) * p
}

/// Filter kernel used by the separable resize passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KernelKind {
    /// Mitchell cubic BC, `B = C = 1/3`, support 2.
    Mitchell,
    /// Lanczos `SincFast × SincFast`, support 3.
    Lanczos,
}

impl KernelKind {
    pub(crate) const fn support(self) -> f64 {
        match self {
            Self::Mitchell => 2.0,
            Self::Lanczos => 3.0,
        }
    }

    pub(crate) fn weight(self, x: f64) -> f64 {
        match self {
            Self::Mitchell => {
                // B = C = 1/3 (computed exactly as IM AcquireResizeFilter).
                const B: f64 = 1.0 / 3.0;
                const C: f64 = 1.0 / 3.0;
                let two_b = 2.0 * B;
                let c0 = 1.0 - B / 3.0;
                let c1 = -3.0 + two_b + C;
                let c2 = 2.0 - 1.5 * B - C;
                let c3 = (4.0 / 3.0) * B + 4.0 * C;
                let c4 = -8.0 * C - two_b;
                let c5 = B + 5.0 * C;
                let c6 = (-1.0 / 6.0) * B - C;
                let x = x.abs();
                if x < 1.0 {
                    c0 + x * (x * (c1 + x * c2))
                } else if x < 2.0 {
                    c3 + x * (c4 + x * (c5 + x * c6))
                } else {
                    0.0
                }
            }
            Self::Lanczos => {
                let ax = x.abs();
                sinc_fast(ax / 3.0) * sinc_fast(ax)
            }
        }
    }
}

/// IM default filter selection (`ResizeImage`, `resize.c:4034-4044`).
///
/// Explicit `-filter` is out of Phase 2 scope. `Point` for unchanged
/// dimensions is handled by the identity clone before this is called.
pub(crate) fn select_kernel(
    class: ImageClass,
    has_alpha: bool,
    x_factor: f64,
    y_factor: f64,
) -> KernelKind {
    if class == ImageClass::Pseudo || has_alpha || (x_factor * y_factor) > 1.0 {
        KernelKind::Mitchell
    } else {
        KernelKind::Lanczos
    }
}

struct ImageLayout {
    width: usize,
    height: usize,
    channels: usize,
    alpha_index: Option<usize>,
    color_channels: usize,
}

impl ImageLayout {
    fn from_image(image: &Image) -> Self {
        let channels = image.channels();
        let entries = image.channel_map().entries();
        let alpha_index = entries
            .iter()
            .find(|e| e.channel == PixelChannel::Alpha)
            .map(|e| e.offset as usize);
        let color_channels = channels - usize::from(alpha_index.is_some());
        Self {
            width: image.width() as usize,
            height: image.height() as usize,
            channels,
            alpha_index,
            color_channels,
        }
    }
}

/// Separable one-dimensional filtering pass over a row-major Q16 raster.
///
/// `horizontal` filters along columns (width changes); otherwise along rows
/// (height changes). Results are quantised to `u16` via `ClampToQuantum`.
fn filter_pass(
    src: &[u16],
    layout: &ImageLayout,
    out_len: usize,
    factor: f64,
    horizontal: bool,
    kernel: KernelKind,
) -> (Vec<u16>, usize, usize) {
    let in_len = if horizontal {
        layout.width
    } else {
        layout.height
    };
    let other_len = if horizontal {
        layout.height
    } else {
        layout.width
    };
    let (out_w, out_h) = if horizontal {
        (out_len, layout.height)
    } else {
        (layout.width, out_len)
    };
    let channels = layout.channels;
    let mut dst = vec![0u16; out_w * out_h * channels];

    let mut scale_raw = (1.0 / factor + EPS).max(1.0);
    let mut support = scale_raw * kernel.support();
    if support < 0.5 {
        support = 0.5;
        scale_raw = 1.0;
    }
    let scale = safe_reciprocal(scale_raw);

    let mut weights: Vec<f64> = Vec::new();
    let mut num: Vec<f64> = Vec::new();

    for o in 0..out_len {
        let bisect = (o as f64 + 0.5) / factor + EPS;
        let start = (bisect - support + 0.5).max(0.0) as usize;
        let stop = (bisect + support + 0.5).min(in_len as f64) as usize;
        let n = stop.saturating_sub(start);
        if n == 0 {
            continue;
        }

        weights.clear();
        weights.reserve(n);
        let mut density = 0.0;
        for k in 0..n {
            let p = (start + k) as f64;
            let w = kernel.weight(scale * (p - bisect + 0.5));
            weights.push(w);
            density += w;
        }
        if density != 0.0 && density != 1.0 {
            let d = safe_reciprocal(density);
            for w in &mut weights {
                *w *= d;
            }
        }

        for other in 0..other_len {
            let src_offset = |p: usize| -> usize {
                if horizontal {
                    (other * layout.width + p) * channels
                } else {
                    (p * layout.width + other) * channels
                }
            };
            let dst_offset = if horizontal {
                (other * out_w + o) * channels
            } else {
                (o * out_w + other) * channels
            };

            if let Some(alpha_index) = layout.alpha_index {
                let ncolor = layout.color_channels;
                num.clear();
                num.resize(ncolor, 0.0);
                let mut gamma = 0.0;
                for (k, &w) in weights.iter().enumerate() {
                    let base = src_offset(start + k);
                    let a = w * QSCALE * f64::from(src[base + alpha_index]);
                    for (c, n) in num.iter_mut().enumerate() {
                        *n += a * f64::from(src[base + c]);
                    }
                    gamma += a;
                }
                gamma = safe_reciprocal(gamma);
                for (c, n) in num.iter().enumerate() {
                    dst[dst_offset + c] = clamp_to_quantum(gamma * *n);
                }
                let mut acc = 0.0;
                for (k, &w) in weights.iter().enumerate() {
                    let base = src_offset(start + k);
                    acc += w * f64::from(src[base + alpha_index]);
                }
                dst[dst_offset + alpha_index] = clamp_to_quantum(acc);
            } else {
                for c in 0..channels {
                    let mut acc = 0.0;
                    for (k, &w) in weights.iter().enumerate() {
                        let base = src_offset(start + k);
                        acc += w * f64::from(src[base + c]);
                    }
                    dst[dst_offset + c] = clamp_to_quantum(acc);
                }
            }
        }
    }

    (dst, out_w, out_h)
}

/// Reads the image into a row-major Q16 (`u16`) buffer, widening U8 by ×257.
fn read_to_q16(image: &Image, layout: &ImageLayout) -> Result<Vec<u16>, Error> {
    let row_len = layout.width * layout.channels;
    let mut out = vec![0u16; layout.width * layout.height * layout.channels];
    match image.format() {
        SampleFormat::U16 => {
            for y in 0..layout.height {
                let mut row = vec![0u16; row_len];
                image.read_row(y as u32, &mut RowMut::U16(&mut row))?;
                out[y * row_len..(y + 1) * row_len].copy_from_slice(&row);
            }
        }
        SampleFormat::U8 => {
            for y in 0..layout.height {
                let mut row = vec![0u8; row_len];
                image.read_row(y as u32, &mut RowMut::U8(&mut row))?;
                let dst = &mut out[y * row_len..(y + 1) * row_len];
                for (d, v) in dst.iter_mut().zip(row.iter()) {
                    *d = quantize::u8_to_u16(*v);
                }
            }
        }
        SampleFormat::F32 => {
            return Err(Error::UnsupportedOperation("resize F32 HDRI"));
        }
        _ => {
            return Err(Error::UnsupportedOperation(
                "resize unsupported sample format",
            ))
        }
    }
    Ok(out)
}

/// Writes a row-major Q16 buffer into a freshly created output image with the
/// input's storage format (U16 direct, or U8 via `ScaleQuantumToChar`).
fn write_from_q16(
    out: &mut Image,
    q16: &[u16],
    width: usize,
    height: usize,
    channels: usize,
) -> Result<(), Error> {
    let row_len = width * channels;
    match out.format() {
        SampleFormat::U16 => {
            for y in 0..height {
                let row = &q16[y * row_len..(y + 1) * row_len];
                out.write_row(y as u32, RowRef::U16(row))?;
            }
        }
        SampleFormat::U8 => {
            let mut row = vec![0u8; row_len];
            for y in 0..height {
                let src = &q16[y * row_len..(y + 1) * row_len];
                for (d, q) in row.iter_mut().zip(src.iter()) {
                    *d = quantize::scale_quantum_to_char(*q);
                }
                out.write_row(y as u32, RowRef::U8(&row))?;
            }
        }
        SampleFormat::F32 => {
            return Err(Error::UnsupportedOperation("resize F32 HDRI"));
        }
        _ => {
            return Err(Error::UnsupportedOperation(
                "resize unsupported sample format",
            ))
        }
    }
    Ok(())
}

fn make_output_image(image: &Image, cols: u32, rows: u32) -> Result<Image, Error> {
    let geometry = Geometry::new(cols, rows)?;
    let mut out = Image::new(
        geometry,
        image.colorspace(),
        image.alpha_trait(),
        image.format(),
        image.depth(),
        image.limits(),
    )?;
    let src = image.header();
    let dst = out.header_mut();
    dst.page = src.page;
    dst.scene = src.scene;
    dst.delay = src.delay;
    dst.duration = src.duration;
    dst.ticks_per_second = src.ticks_per_second;
    dst.iterations = src.iterations;
    dst.start_loop = src.start_loop;
    dst.dispose = src.dispose;
    dst.orientation = src.orientation;
    dst.compression = src.compression;
    dst.quality = src.quality;
    dst.resolution = src.resolution;
    dst.gamma = src.gamma;
    dst.background = src.background;
    dst.border = src.border;
    dst.matte = src.matte;
    dst.transparent = src.transparent;
    dst.rendering_intent = src.rendering_intent;
    dst.intensity = src.intensity;
    dst.filename = src.filename.clone();
    dst.magick = src.magick.clone();
    dst.metadata = src.metadata.clone();
    Ok(out)
}

/// Resizes `image` to the dimensions resolved by `geometry`, matching
/// ImageMagick 7.1.2-38 Q16 pixel-for-pixel (spec §4.10).
///
/// The output preserves the input colorspace, alpha trait, sample format,
/// depth and metadata. U16 storage follows the Q16 path directly; U8 storage
/// is widened (`v * 257`), filtered in Q16 and narrowed with
/// `ScaleQuantumToChar`; F32 HDRI returns
/// [`Error::UnsupportedOperation`] (IM HDRI formulas are out of the Q16
/// spike's scope and handled in a later lot). `AlphaTrait::Premultiplied`
/// inputs are rejected with [`Error::UnsupportedOperation`] as well: the
/// filter implements the straight-alpha formula, so premultiplied pixels
/// cannot be labelled faithfully yet (`Straight`/`None` are unaffected).
pub fn resize(image: &Image, geometry: ResizeGeometry) -> Result<Image, Error> {
    let width = image.width();
    let height = image.height();
    let (cols, rows) = geometry.target_dimensions(width, height)?;

    if cols == width && rows == height {
        return Ok(image.clone_image());
    }

    if image.format() == SampleFormat::F32 {
        return Err(Error::UnsupportedOperation("resize F32 HDRI"));
    }
    if image.alpha_trait() == AlphaTrait::Premultiplied {
        return Err(Error::UnsupportedOperation("resize Premultiplied alpha"));
    }
    if !matches!(image.colorspace(), c if c.is_supported_phase2()) {
        return Err(Error::UnsupportedColorspace(image.colorspace()));
    }

    // Validate dimensions, structural limits and the memory budget before
    // reading or filtering anything (no allocation past the limits).
    let mut out = make_output_image(image, cols, rows)?;

    let layout = ImageLayout::from_image(image);
    let limits = image.limits();
    let check_intermediate = |w: u32, h: u32| -> Result<(), Error> {
        if w > limits.max_width || h > limits.max_height {
            return Err(Error::DimensionLimitExceeded {
                width: w,
                height: h,
                max_width: limits.max_width,
                max_height: limits.max_height,
            });
        }
        let required = u64::from(w)
            .checked_mul(u64::from(h))
            .and_then(|v| v.checked_mul(layout.channels as u64))
            .and_then(|v| v.checked_mul(2))
            .ok_or(Error::AllocationLimitExceeded {
                required_bytes: u64::MAX,
                limit_bytes: limits.max_memory_bytes,
            })?;
        if required > limits.max_memory_bytes {
            return Err(Error::AllocationLimitExceeded {
                required_bytes: required,
                limit_bytes: limits.max_memory_bytes,
            });
        }
        Ok(())
    };

    let src = read_to_q16(image, &layout)?;

    let x_factor = cols as f64 * safe_reciprocal(f64::from(width));
    let y_factor = rows as f64 * safe_reciprocal(f64::from(height));
    let kernel = select_kernel(
        image.class(),
        image.alpha_trait() != AlphaTrait::None,
        x_factor,
        y_factor,
    );

    // Intermediate pass is quantised to u16 before the second pass.
    let (q16, out_w, out_h) = if x_factor > CACHE_PENALTY_FACTOR * y_factor {
        // Horizontal first, then vertical.
        check_intermediate(cols, height)?;
        let (tmp, tmp_w, tmp_h) = filter_pass(&src, &layout, cols as usize, x_factor, true, kernel);
        let tmp_layout = ImageLayout {
            width: tmp_w,
            height: tmp_h,
            ..layout
        };
        filter_pass(&tmp, &tmp_layout, rows as usize, y_factor, false, kernel)
    } else {
        // Vertical first, then horizontal (both gate fixtures).
        check_intermediate(width, rows)?;
        let (tmp, tmp_w, tmp_h) =
            filter_pass(&src, &layout, rows as usize, y_factor, false, kernel);
        let tmp_layout = ImageLayout {
            width: tmp_w,
            height: tmp_h,
            ..layout
        };
        filter_pass(&tmp, &tmp_layout, cols as usize, x_factor, true, kernel)
    };
    write_from_q16(&mut out, &q16, out_w, out_h, layout.channels)?;
    out.validate()?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_filter_selection_matches_im_rules() {
        // Direct RGB 17x13 downscale 50%: 9/17 * 7/13 < 1 => Lanczos.
        assert_eq!(
            select_kernel(ImageClass::Direct, false, 9.0 / 17.0, 7.0 / 13.0),
            KernelKind::Lanczos
        );
        // Alpha present => Mitchell.
        assert_eq!(
            select_kernel(ImageClass::Direct, true, 9.0 / 17.0, 7.0 / 13.0),
            KernelKind::Mitchell
        );
        // PseudoClass (palette) => Mitchell even without alpha.
        assert_eq!(
            select_kernel(ImageClass::Pseudo, false, 9.0 / 17.0, 7.0 / 13.0),
            KernelKind::Mitchell
        );
        // Upscale (x_factor * y_factor > 1) => Mitchell.
        assert_eq!(
            select_kernel(ImageClass::Direct, false, 64.0 / 17.0, 49.0 / 13.0),
            KernelKind::Mitchell
        );
        // Mixed factor product > 1 => Mitchell.
        assert_eq!(
            select_kernel(ImageClass::Direct, false, 2.0, 0.75),
            KernelKind::Mitchell
        );
        // Product < 1 with one factor above 1 => Lanczos.
        assert_eq!(
            select_kernel(ImageClass::Direct, false, 1.2, 0.5),
            KernelKind::Lanczos
        );
    }

    #[test]
    fn mitchell_coefficients_match_plan() {
        let k = KernelKind::Mitchell;
        assert_eq!(k.support(), 2.0);
        assert_eq!(k.weight(0.0), 8.0 / 9.0);
        // At |x| = 1 the second branch gives c3+c4+c5+c6 = 1/18.
        let at_one = k.weight(1.0);
        assert!(
            (at_one - (1.0 / 18.0)).abs() < 1e-15,
            "mitchell(1)={at_one}"
        );
        assert_eq!(k.weight(2.0), 0.0);
        assert_eq!(k.weight(2.5), 0.0);
    }

    #[test]
    fn lanczos_kernel_support_and_endpoints() {
        let k = KernelKind::Lanczos;
        assert_eq!(k.support(), 3.0);
        // SincFast polynomial gives ~1 - 2.2e-8 at 0 (squared here) and
        // exactly 0 at 1.
        assert!((k.weight(0.0) - 1.0).abs() < 1e-6);
        assert!(k.weight(1.0).abs() < 1e-15);
    }

    #[test]
    fn clamp_to_quantum_matches_im() {
        assert_eq!(clamp_to_quantum(f64::NAN), 0);
        assert_eq!(clamp_to_quantum(-1.0), 0);
        assert_eq!(clamp_to_quantum(0.0), 0);
        assert_eq!(clamp_to_quantum(0.49), 0);
        assert_eq!(clamp_to_quantum(0.5), 1);
        assert_eq!(clamp_to_quantum(65_533.5), 65_534);
        assert_eq!(clamp_to_quantum(65_534.5), 65_535);
        assert_eq!(clamp_to_quantum(65_535.0), 65_535);
        assert_eq!(clamp_to_quantum(70_000.0), 65_535);
        assert_eq!(clamp_to_quantum(f64::INFINITY), 65_535);
    }

    #[test]
    fn safe_reciprocal_handles_zero_and_small_values() {
        assert_eq!(safe_reciprocal(0.0), 1.0 / EPS);
        assert_eq!(safe_reciprocal(0.5), 2.0);
        assert_eq!(safe_reciprocal(-1.0), -1.0);
        assert_eq!(safe_reciprocal(-EPS / 2.0), -1.0 / EPS);
    }

    #[test]
    fn scale_quantum_to_char_exhaustive_equals_floor_div_257() {
        for q in 0..=u16::MAX {
            let expected = ((u32::from(q) + 128) / 257) as u8;
            assert_eq!(quantize::scale_quantum_to_char(q), expected, "q={q}");
        }
    }
}
