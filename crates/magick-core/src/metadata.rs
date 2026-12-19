//! Image metadata: raw binary profiles, text properties and transient artifacts.
//!
//! Profile payloads (ICC, EXIF, XMP, IPTC, 8BIM, …) are preserved byte for
//! byte as opaque data; no structured EXIF extraction or ICC transforms are
//! performed in Phase 2. All maps are `BTreeMap`s for deterministic order.

use core::fmt;
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::error::Error;

/// Validated profile name: non-empty ASCII lowercase `[a-z0-9_-]`.
///
/// [`ProfileName::new`] is strict: uppercase or otherwise invalid input is
/// rejected with [`Error::InvalidProfileName`]. The [`Metadata`] helpers
/// (`profile`, `set_profile`, `remove_profile`) lowercase the key before
/// validating, so callers can pass `"ICC"` and address the stored `icc`
/// profile.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProfileName(String);

impl ProfileName {
    /// Canonical name of the ICC profile.
    pub const ICC: &'static str = "icc";
    /// Canonical name of the EXIF profile.
    pub const EXIF: &'static str = "exif";
    /// Canonical name of the XMP profile.
    pub const XMP: &'static str = "xmp";
    /// Canonical name of the IPTC profile.
    pub const IPTC: &'static str = "iptc";
    /// Canonical name of the 8BIM (Photoshop) profile.
    pub const EIGHT_BIM: &'static str = "8bim";

    /// Validates a canonical profile name (`[a-z0-9_-]+`).
    ///
    /// Rejects empty names, uppercase letters, whitespace, path separators
    /// and non-ASCII bytes with [`Error::InvalidProfileName`].
    pub fn new(name: &str) -> Result<Self, Error> {
        let valid = !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
        if valid {
            Ok(Self(name.to_string()))
        } else {
            Err(Error::InvalidProfileName(name.to_string()))
        }
    }

    /// Borrowed canonical name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ProfileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl AsRef<str> for ProfileName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

/// A raw metadata profile (name + opaque bytes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    /// Canonical profile name.
    pub name: ProfileName,
    /// Raw profile bytes, preserved exactly.
    pub data: Arc<[u8]>,
}

/// Image metadata container (profiles, properties, artifacts).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Metadata {
    profiles: BTreeMap<ProfileName, Profile>,
    properties: BTreeMap<String, String>,
    artifacts: BTreeMap<String, String>,
}

impl Metadata {
    /// Lowercases `name` then validates it as a profile name.
    fn profile_key(name: &str) -> Result<ProfileName, Error> {
        let lowered = name.to_ascii_lowercase();
        ProfileName::new(&lowered).map_err(|_| Error::InvalidProfileName(name.to_string()))
    }

    /// Looks up a profile by name (case-insensitive lookup).
    pub fn profile(&self, name: &str) -> Option<&Profile> {
        let key = Self::profile_key(name).ok()?;
        self.profiles.get(&key)
    }

    /// Sets/replaces a raw profile.
    ///
    /// The key is lowercased before validation; invalid names return
    /// [`Error::InvalidProfileName`]. Bytes are stored untouched, including
    /// embedded NUL and `0xFF` bytes.
    pub fn set_profile(&mut self, name: &str, data: impl Into<Arc<[u8]>>) -> Result<(), Error> {
        let key = Self::profile_key(name)?;
        let profile = Profile {
            name: key.clone(),
            data: data.into(),
        };
        self.profiles.insert(key, profile);
        Ok(())
    }

    /// Removes a profile by name (case-insensitive lookup), returning it if
    /// present.
    pub fn remove_profile(&mut self, name: &str) -> Option<Profile> {
        let key = Self::profile_key(name).ok()?;
        self.profiles.remove(&key)
    }

    /// Iterates profiles in deterministic (name-sorted) order.
    pub fn profiles(&self) -> impl Iterator<Item = &Profile> {
        self.profiles.values()
    }

    /// Number of stored profiles.
    pub fn profile_count(&self) -> usize {
        self.profiles.len()
    }

    /// Looks up a text property.
    pub fn property(&self, key: &str) -> Option<&str> {
        self.properties.get(key).map(String::as_str)
    }

    /// Sets a text property (e.g. `comment`, `label`, `caption`).
    pub fn set_property(&mut self, key: &str, value: impl Into<String>) {
        self.properties.insert(key.to_string(), value.into());
    }

    /// Iterates properties in deterministic key order.
    pub fn properties(&self) -> impl Iterator<Item = (&str, &str)> {
        self.properties
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// Returns the `comment` property.
    pub fn comment(&self) -> Option<&str> {
        self.property("comment")
    }

    /// Sets the `comment` property.
    pub fn set_comment(&mut self, text: impl Into<String>) {
        self.set_property("comment", text);
    }

    /// Looks up a transient artifact.
    pub fn artifact(&self, key: &str) -> Option<&str> {
        self.artifacts.get(key).map(String::as_str)
    }

    /// Sets a transient artifact (e.g. `png:compression-level`).
    pub fn set_artifact(&mut self, key: &str, value: impl Into<String>) {
        self.artifacts.insert(key.to_string(), value.into());
    }

    /// Iterates artifacts in deterministic key order.
    pub fn artifacts(&self) -> impl Iterator<Item = (&str, &str)> {
        self.artifacts.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// `-strip`: clears profiles and properties, keeping transient artifacts.
    pub fn strip(&mut self) {
        self.profiles.clear();
        self.properties.clear();
    }

    /// Returns a copy without transient artifacts (for encoding/serialisation).
    pub fn without_artifacts(&self) -> Metadata {
        let mut copy = self.clone();
        copy.artifacts.clear();
        copy
    }

    /// Validates stored profile names and key/profile consistency (invariant
    /// I12): every key is a valid lowercase name and matches `Profile.name`.
    pub fn validate(&self) -> Result<(), Error> {
        for (key, profile) in &self.profiles {
            ProfileName::new(key.as_str())?;
            if profile.name != *key {
                return Err(Error::InvalidProfileName(key.as_str().to_string()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_name_validation_is_strict() {
        for good in ["icc", "exif", "xmp", "iptc", "8bim", "a-z_0-9", "custom-1"] {
            let name = ProfileName::new(good).unwrap();
            assert_eq!(name.as_str(), good);
            assert_eq!(name.to_string(), good);
        }
        for bad in ["", "ICC", "Exif", "ic c", "icc/", "é", "a.b", "a\n"] {
            let err = ProfileName::new(bad).unwrap_err();
            assert!(
                matches!(&err, Error::InvalidProfileName(s) if s == bad),
                "input {bad:?} -> {err:?}"
            );
        }
        assert_eq!(ProfileName::ICC, "icc");
        assert_eq!(ProfileName::EXIF, "exif");
        assert_eq!(ProfileName::XMP, "xmp");
        assert_eq!(ProfileName::IPTC, "iptc");
        assert_eq!(ProfileName::EIGHT_BIM, "8bim");
    }

    #[test]
    fn profile_binary_payloads_preserved_exactly() {
        let mut metadata = Metadata::default();
        let bytes: Vec<u8> = (0u16..=255).map(|b| b as u8).collect();
        metadata.set_profile("ICC", bytes.clone()).unwrap();
        let stored = metadata.profile("icc").unwrap();
        assert_eq!(stored.name.as_str(), "icc");
        assert_eq!(&*stored.data, bytes.as_slice());
        // Case-insensitive lookup.
        assert_eq!(&*metadata.profile("ICC").unwrap().data, bytes.as_slice());
        assert_eq!(metadata.profile_count(), 1);
        // remove returns the profile and is case-insensitive.
        let removed = metadata.remove_profile("Icc").unwrap();
        assert_eq!(&*removed.data, bytes.as_slice());
        assert!(metadata.profile("icc").is_none());
        assert!(metadata.remove_profile("ICC").is_none());
        assert_eq!(metadata.profile_count(), 0);
    }

    #[test]
    fn profile_invalid_names_rejected_by_metadata() {
        let mut metadata = Metadata::default();
        for bad in ["", "bad name", "ICC ", "é", "a/b", "a\n"] {
            let err = metadata.set_profile(bad, vec![1u8, 2]).unwrap_err();
            assert!(
                matches!(&err, Error::InvalidProfileName(_)),
                "input {bad:?} -> {err:?}"
            );
        }
        assert!(metadata.profile("").is_none());
        assert!(metadata.profile("bad name").is_none());
        assert!(metadata.remove_profile("a/b").is_none());
        assert_eq!(metadata.profile_count(), 0);
    }

    #[test]
    fn profiles_are_sorted_deterministically() {
        let mut metadata = Metadata::default();
        metadata.set_profile("xmp", vec![3u8]).unwrap();
        metadata.set_profile("icc", vec![1u8]).unwrap();
        metadata.set_profile("exif", vec![2u8]).unwrap();
        let names: Vec<&str> = metadata.profiles().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["exif", "icc", "xmp"]);
    }

    #[test]
    fn properties_and_comment() {
        let mut metadata = Metadata::default();
        metadata.set_property("label", "hello");
        metadata.set_comment("a comment");
        assert_eq!(metadata.property("label"), Some("hello"));
        assert_eq!(metadata.comment(), Some("a comment"));
        assert_eq!(metadata.property("missing"), None);
        assert_eq!(metadata.comment(), Some("a comment"));
        let props: Vec<(&str, &str)> = metadata.properties().collect();
        assert_eq!(props, vec![("comment", "a comment"), ("label", "hello")]);
    }

    #[test]
    fn artifacts_are_transient_and_strip_keeps_them() {
        let mut metadata = Metadata::default();
        metadata.set_profile("icc", vec![1u8, 0, 255]).unwrap();
        metadata.set_property("comment", "text");
        metadata.set_artifact("png:compression-level", "9");
        assert_eq!(metadata.artifact("png:compression-level"), Some("9"));
        assert_eq!(metadata.artifact("missing"), None);

        let without = metadata.without_artifacts();
        assert!(without.artifact("png:compression-level").is_none());
        assert_eq!(without.property("comment"), Some("text"));
        assert!(without.profile("icc").is_some());
        // Original still has its artifact.
        assert_eq!(metadata.artifact("png:compression-level"), Some("9"));

        metadata.strip();
        assert!(metadata.profile("icc").is_none());
        assert_eq!(metadata.property("comment"), None);
        assert_eq!(metadata.comment(), None);
        assert_eq!(metadata.artifact("png:compression-level"), Some("9"));
        assert_eq!(
            metadata.artifacts().collect::<Vec<_>>(),
            vec![("png:compression-level", "9")]
        );
    }

    #[test]
    fn validate_accepts_valid_and_rejects_corrupted_entries() {
        let mut metadata = Metadata::default();
        metadata.set_profile("icc", vec![1u8]).unwrap();
        metadata.validate().unwrap();

        // Inject an uppercase key directly (I12 negative test).
        let mut corrupted = Metadata::default();
        let bad_name = ProfileName("ICC".to_string());
        corrupted.profiles.insert(
            bad_name.clone(),
            Profile {
                name: bad_name,
                data: Arc::from([1u8].as_slice()),
            },
        );
        let err = corrupted.validate().unwrap_err();
        assert!(matches!(err, Error::InvalidProfileName(_)));

        // Key/profile name mismatch.
        let mut mismatch = Metadata::default();
        let key = ProfileName::new("icc").unwrap();
        let other = ProfileName::new("exif").unwrap();
        mismatch.profiles.insert(
            key,
            Profile {
                name: other,
                data: Arc::from([1u8].as_slice()),
            },
        );
        let err = mismatch.validate().unwrap_err();
        assert!(matches!(err, Error::InvalidProfileName(s) if s == "icc"));
    }
}
