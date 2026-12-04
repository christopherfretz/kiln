//! The clang `availability` attribute's arguments
//! ([`crate::attr::AttrKind::AVAILABILITY`]; WP-4306): its versions,
//! flags and strings, stored as the raw words of an [`IdLists`] list (the
//! node's `b`), and clang's platform-name tables.
#![warn(missing_docs)]

use std::cmp::Ordering;
use std::fmt;

use kiln_source::symbol::Symbol;

use crate::ids::{ListId, RawId};
use crate::lists::IdLists;

/// A version `major[.minor[.subminor]]` as written (clang `VersionTuple`):
/// the components compare as numbers, an absent one as 0, and print as
/// written (`10_1` prints `10.1`). All zero is the empty version.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Version {
    /// The major component.
    pub major: u32,
    /// The minor component, if written.
    pub minor: Option<u32>,
    /// The subminor component, if written.
    pub subminor: Option<u32>,
}

impl Version {
    /// The components, an absent one 0 (clang compares and tests
    /// emptiness this way).
    pub fn key(self) -> (u32, u32, u32) {
        (self.major, self.minor.unwrap_or(0), self.subminor.unwrap_or(0))
    }

    /// No version (clang `VersionTuple::empty`).
    pub fn is_empty(self) -> bool {
        self.key() == (0, 0, 0)
    }

    /// Compares by components (clang `VersionTuple::operator<`).
    pub fn cmp_key(self, other: Version) -> Ordering {
        self.key().cmp(&other.key())
    }

    /// Equal components (clang `VersionTuple::operator==`: `10` is
    /// `10.0`).
    pub fn same(self, other: Version) -> bool {
        self.key() == other.key()
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.major)?;
        if let Some(m) = self.minor {
            write!(f, ".{m}")?;
            if let Some(s) = self.subminor {
                write!(f, ".{s}")?;
            }
        }
        Ok(())
    }
}

/// The arguments of one `availability` attribute after its platform.
/// `message` and `replacement` hold the strings' text (diagnostic-escaped,
/// as a `deprecated` message prints).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Availability {
    /// `introduced=`.
    pub introduced: Version,
    /// `deprecated=`.
    pub deprecated: Version,
    /// `obsoleted=`.
    pub obsoleted: Version,
    /// `unavailable` (or `introduced=NA`).
    pub unavailable: bool,
    /// `strict`.
    pub strict: bool,
    /// `message="..."`.
    pub message: Option<Symbol>,
    /// `replacement="..."`.
    pub replacement: Option<Symbol>,
}

/// What the roles table (`crate::roles`) says an `availability` node's
/// `b` list holds: plain words but for the two `Symbol` words.
pub const WORDS_ROLE: &str =
    "availability::Availability words (MESSAGE_WORD, REPLACEMENT_WORD: Symbols)";

/// The number of words of an [`Availability`] list.
pub const WORDS: usize = 12;
/// Word index of the flags (bit 0 unavailable, 1 strict, 2 message
/// present, 3 replacement present).
pub const FLAGS_WORD: usize = 9;
/// Word index of the message's `Symbol` (when flag bit 2 is set).
pub const MESSAGE_WORD: usize = 10;
/// Word index of the replacement's `Symbol` (when flag bit 3 is set).
pub const REPLACEMENT_WORD: usize = 11;

const F_UNAVAILABLE: u32 = 1;
const F_STRICT: u32 = 2;
/// Flag bit: a message is present ([`MESSAGE_WORD`]).
pub const F_MESSAGE: u32 = 4;
/// Flag bit: a replacement is present ([`REPLACEMENT_WORD`]).
pub const F_REPLACEMENT: u32 = 8;

fn put_version(w: &mut [u32], v: Version) {
    w[0] = v.major;
    w[1] = v.minor.map_or(0, |m| m.wrapping_add(1));
    w[2] = v.subminor.map_or(0, |s| s.wrapping_add(1));
}

fn get_version(w: &[u32]) -> Version {
    let opt = |x: u32| x.checked_sub(1);
    Version { major: w[0], minor: opt(w[1]), subminor: opt(w[2]) }
}

impl Availability {
    /// The list words: three per version (major, minor + 1, subminor +
    /// 1; 0 absent) for introduced, deprecated, obsoleted, then the
    /// flags, the message and the replacement.
    pub fn to_words(&self) -> [u32; WORDS] {
        let mut w = [0u32; WORDS];
        put_version(&mut w[0..3], self.introduced);
        put_version(&mut w[3..6], self.deprecated);
        put_version(&mut w[6..9], self.obsoleted);
        let mut flags = 0;
        if self.unavailable {
            flags |= F_UNAVAILABLE;
        }
        if self.strict {
            flags |= F_STRICT;
        }
        if let Some(m) = self.message {
            flags |= F_MESSAGE;
            w[MESSAGE_WORD] = m.index();
        }
        if let Some(r) = self.replacement {
            flags |= F_REPLACEMENT;
            w[REPLACEMENT_WORD] = r.index();
        }
        w[FLAGS_WORD] = flags;
        w
    }

    /// Decodes [`Availability::to_words`]; `None` for a list of another
    /// length.
    pub fn from_words(w: &[u32]) -> Option<Availability> {
        if w.len() != WORDS {
            return None;
        }
        let flags = w[FLAGS_WORD];
        let sym = |bit: u32, i: usize| (flags & bit != 0).then(|| Symbol::from_index(w[i]));
        Some(Availability {
            introduced: get_version(&w[0..3]),
            deprecated: get_version(&w[3..6]),
            obsoleted: get_version(&w[6..9]),
            unavailable: flags & F_UNAVAILABLE != 0,
            strict: flags & F_STRICT != 0,
            message: sym(F_MESSAGE, MESSAGE_WORD),
            replacement: sym(F_REPLACEMENT, REPLACEMENT_WORD),
        })
    }

    /// Stores the words as a new list.
    pub fn push(&self, lists: &mut IdLists) -> ListId {
        lists.push_raw(&self.to_words())
    }

    /// The arguments an [`crate::attr::AttrKind::AVAILABILITY`] node's
    /// `b` names.
    pub fn of_list(lists: &IdLists, b: u32) -> Option<Availability> {
        let list = ListId::from_raw(b)?;
        Availability::from_words(lists.get(list))
    }
}

/// clang `AvailabilityAttr::canonicalizePlatformName`: the platform an
/// alternative spelling names (`iOS` is `ios`, `visionOS` is `xros`).
/// The parser also maps `macosx` to `macos` first.
pub fn canonical_platform(name: &str) -> &str {
    match name {
        "macosx" | "iOS" | "macOS" | "tvOS" | "watchOS" | "macCatalyst" | "visionOS"
        | "visionos" | "ShaderModel" => match name {
            "macosx" | "macOS" => "macos",
            "iOS" => "ios",
            "tvOS" => "tvos",
            "watchOS" => "watchos",
            "macCatalyst" => "maccatalyst",
            "ShaderModel" => "shadermodel",
            _ => "xros",
        },
        "macosx_app_extension" | "macOSApplicationExtension" => "macos_app_extension",
        "iOSApplicationExtension" => "ios_app_extension",
        "tvOSApplicationExtension" => "tvos_app_extension",
        "watchOSApplicationExtension" => "watchos_app_extension",
        "macCatalystApplicationExtension" => "maccatalyst_app_extension",
        "visionOSApplicationExtension" | "visionos_app_extension" => "xros_app_extension",
        _ => name,
    }
}

/// clang `AvailabilityAttr::getPrettyPlatformName`: how a diagnostic
/// names a platform; `None` for one clang does not know (`unknown
/// platform` warning; the diagnostics then print the name as written).
pub fn pretty_platform(name: &str) -> Option<&'static str> {
    Some(match name {
        "android" => "Android",
        "fuchsia" => "Fuchsia",
        "ios" => "iOS",
        "macos" => "macOS",
        "tvos" => "tvOS",
        "watchos" => "watchOS",
        "driverkit" => "DriverKit",
        "ios_app_extension" => "iOS (App Extension)",
        "macos_app_extension" => "macOS (App Extension)",
        "tvos_app_extension" => "tvOS (App Extension)",
        "watchos_app_extension" => "watchOS (App Extension)",
        "maccatalyst" => "macCatalyst",
        "maccatalyst_app_extension" => "macCatalyst (App Extension)",
        "xros" => "visionOS",
        "xros_app_extension" => "visionOS (App Extension)",
        "swift" => "Swift",
        "shadermodel" => "Shader Model",
        "ohos" => "OpenHarmony OS",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_round_trip() {
        let a = Availability {
            introduced: Version { major: 10, minor: Some(0), subminor: None },
            deprecated: Version { major: 24, minor: None, subminor: None },
            obsoleted: Version::default(),
            unavailable: false,
            strict: true,
            message: Some(Symbol::from_index(7)),
            replacement: None,
        };
        assert_eq!(Availability::from_words(&a.to_words()), Some(a));
        assert_eq!(a.introduced.to_string(), "10.0");
        assert!(a.introduced.same(Version { major: 10, minor: None, subminor: None }));
        assert!(a.obsoleted.is_empty());
    }

    #[test]
    fn platform_names() {
        assert_eq!(canonical_platform("macosx"), "macos");
        assert_eq!(canonical_platform("visionos"), "xros");
        assert_eq!(pretty_platform("android"), Some("Android"));
        assert_eq!(pretty_platform("ios_app_extension"), Some("iOS (App Extension)"));
        assert_eq!(pretty_platform("windows"), None);
    }
}
