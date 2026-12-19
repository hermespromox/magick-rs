//! `identify -format` substitution (spec §7.2, plan Task 12).
//!
//! Supported specifiers: `%m` (format), `%w` (width), `%h` (height),
//! `%z` (depth bits), `%[colorspace]` (display name) and `%%` (literal `%`).
//! Unknown `%[...]` attributes are reported as an error; any other `%x` is
//! left literal. `%wx%h` reads as `%w` + literal `x` + `%h`.

use magick_coders::detect_format;
use magick_core::{Colorspace, Image};

/// Values available to the format expander for one image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdentifyFields {
    pub magick: String,
    pub width: u32,
    pub height: u32,
    pub colorspace: Colorspace,
    pub depth_bits: u8,
}

/// Display name used by `%[colorspace]` (`sRGB`, `Gray`, `RGB`, `CMYK`, …).
pub fn colorspace_display(colorspace: Colorspace) -> String {
    match colorspace {
        Colorspace::SRGB => "sRGB".to_string(),
        Colorspace::RGB => "RGB".to_string(),
        Colorspace::Gray => "Gray".to_string(),
        Colorspace::LinearGray => "LinearGray".to_string(),
        Colorspace::CMYK => "CMYK".to_string(),
        other => other.to_string(),
    }
}

/// Builds the identify fields from a decoded image, falling back to magic-byte
/// format detection when the decoder did not set `header.magick`.
pub fn identify_fields(image: &Image, bytes: &[u8], path: &str) -> IdentifyFields {
    let magick = image
        .header()
        .magick
        .clone()
        .or_else(|| detect_format(bytes, Some(path)).map(str::to_string))
        .unwrap_or_else(|| "UNKNOWN".to_string());
    IdentifyFields {
        magick,
        width: image.width(),
        height: image.height(),
        colorspace: image.colorspace(),
        depth_bits: image.depth().bits(),
    }
}

/// Expands `format` against `fields`. Returns the unknown attribute without
/// brackets (`"foo"` for `%[foo]`) on error.
pub fn expand_format(format: &str, fields: &IdentifyFields) -> Result<String, String> {
    let mut out = String::with_capacity(format.len());
    let mut chars = format.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '%' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            None => out.push('%'),
            Some('%') => out.push('%'),
            Some('m') => out.push_str(&fields.magick),
            Some('w') => out.push_str(&fields.width.to_string()),
            Some('h') => out.push_str(&fields.height.to_string()),
            Some('z') => out.push_str(&fields.depth_bits.to_string()),
            Some('[') => {
                let mut name = String::new();
                let mut closed = false;
                for c in chars.by_ref() {
                    if c == ']' {
                        closed = true;
                        break;
                    }
                    name.push(c);
                }
                if !closed {
                    return Err(name);
                }
                match name.as_str() {
                    "colorspace" => out.push_str(&colorspace_display(fields.colorspace)),
                    other => return Err(other.to_string()),
                }
            }
            Some(other) => {
                out.push('%');
                out.push(other);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields() -> IdentifyFields {
        IdentifyFields {
            magick: "PNG".to_string(),
            width: 17,
            height: 13,
            colorspace: Colorspace::SRGB,
            depth_bits: 16,
        }
    }

    #[test]
    fn expands_all_documented_specifiers() {
        assert_eq!(
            expand_format("%m %wx%h %[colorspace] %z", &fields()).unwrap(),
            "PNG 17x13 sRGB 16"
        );
    }

    #[test]
    fn depth_reflects_input_bits() {
        let mut f = fields();
        f.depth_bits = 8;
        assert_eq!(
            expand_format("%m %wx%h %[colorspace] %z", &f).unwrap(),
            "PNG 17x13 sRGB 8"
        );
    }

    #[test]
    fn literal_percent_and_unknown_simple_token() {
        assert_eq!(expand_format("100%%", &fields()).unwrap(), "100%");
        assert_eq!(expand_format("%q", &fields()).unwrap(), "%q");
        assert_eq!(expand_format("tail%", &fields()).unwrap(), "tail%");
    }

    #[test]
    fn unknown_attribute_is_an_error() {
        assert_eq!(
            expand_format("%[unknown]", &fields()),
            Err("unknown".to_string())
        );
        assert_eq!(
            expand_format("%[unterminated", &fields()),
            Err("unterminated".to_string())
        );
    }

    #[test]
    fn colorspace_display_names() {
        assert_eq!(colorspace_display(Colorspace::SRGB), "sRGB");
        assert_eq!(colorspace_display(Colorspace::Gray), "Gray");
        assert_eq!(colorspace_display(Colorspace::RGB), "RGB");
        assert_eq!(colorspace_display(Colorspace::CMYK), "CMYK");
    }
}
