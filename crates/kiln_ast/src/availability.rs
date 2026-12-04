//! The clang `availability` attribute's arguments
//! ([`crate::attr::AttrKind::AVAILABILITY`]; WP-4306): its versions,
//! flags and strings, stored as the raw words of an [`IdLists`] list (the
//! node's `b`), clang's platform-name tables, and the queries that need
//! no diagnostics: the redeclaration merge ([`merge`], [`inherit`],
//! [`Ast::chain_availability`]), the verdict of one attribute for the
//! target ([`Ast::check_availability`]) and the weak import of a
//! declaration not yet introduced ([`Ast::availability_weak_imported`],
//! clang `Decl::isWeakImported`).
#![warn(missing_docs)]

use std::cmp::Ordering;
use std::fmt;

use kiln_source::symbol::Symbol;

use crate::Ast;
use crate::attr::{AttrKind, AttrNode};
use crate::ids::{AttrId, DeclId, ListId, RawId};
use crate::lists::IdLists;
use crate::templates::SpecKind;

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

/// One `availability` attribute of a declaration: the node, its decoded
/// arguments, and whether the declaration inherited it (clang
/// `Attr::isInherited`).
#[derive(Clone, Copy, Debug)]
pub struct AvailAttr {
    /// The attribute node ([`AttrKind::AVAILABILITY`]).
    pub node: AttrNode,
    /// Its decoded arguments.
    pub av: Availability,
    /// Inherited from a previous declaration.
    pub inherited: bool,
}

/// clang `AvailabilityResult`, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AvailResult {
    /// Available.
    Available,
    /// Introduced in a later version than the target's (not `strict`):
    /// a weak import (clang `Decl::isWeakImported`).
    NotYetIntroduced,
    /// Deprecated.
    Deprecated,
    /// Unavailable, obsoleted, or `strict` and not yet introduced.
    Unavailable,
}

/// Versions of one `availability` attribute out of order (clang
/// `checkAvailabilityAttr`): `warn_availability_version_ordering`'s
/// arguments after the platform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Misorder {
    /// Which version is too early (0 introduced, 1 deprecated, 2
    /// obsoleted).
    pub early: u32,
    /// That version.
    pub early_version: Version,
    /// Which version it should not follow.
    pub late: u32,
    /// That version.
    pub late_version: Version,
}

/// A diagnostic of [`merge`]; reported by sema, ignored by queries.
#[derive(Clone, Copy, Debug)]
pub enum MergeDiag {
    /// clang `warn_mismatched_availability` at `existing`, with
    /// `note_previous_attribute` at `incoming`.
    Mismatch {
        /// The attribute dropped.
        existing: AttrNode,
        /// The attribute merged in.
        incoming: AttrNode,
    },
    /// The merged versions of `node` are out of order (clang
    /// `warn_availability_version_ordering` at it).
    Misordered {
        /// The attribute the warning is about.
        node: AttrNode,
        /// The versions.
        order: Misorder,
    },
}

/// clang's `availability` priorities: an explicit attribute (0) wins over
/// one a `#pragma clang attribute` applied (1).
fn priority(n: &AttrNode) -> u8 {
    u8::from(n.flags & AttrNode::AVAIL_PRAGMA != 0)
}

/// clang `versionsMatch` (not an override): either is empty, or equal.
fn versions_match(x: Version, y: Version) -> bool {
    x.is_empty() || y.is_empty() || x.same(y)
}

/// clang `checkAvailabilityAttr`: introduced <= deprecated <= obsoleted,
/// else the first pair out of order.
pub fn misordered(v: [Version; 3]) -> Option<Misorder> {
    let [i, d, o] = v;
    let bad = |x: Version, y: Version| !x.is_empty() && !y.is_empty() && x.cmp_key(y).is_gt();
    let (early, early_version, late, late_version) = if bad(i, d) {
        (1, d, 0, i)
    } else if bad(i, o) {
        (2, o, 0, i)
    } else if bad(d, o) {
        (2, o, 1, d)
    } else {
        return None;
    };
    Some(Misorder { early, early_version, late, late_version })
}

/// clang `mergeAvailabilityAttr` (not an override): merges `incoming`
/// into a declaration's attributes `existing`, which may lose
/// attributes; whether `incoming`'s values become a new attribute. Its
/// warnings go to `report`.
pub fn merge(
    existing: &mut Vec<AvailAttr>,
    incoming: &AvailAttr,
    report: &mut dyn FnMut(MergeDiag),
) -> bool {
    let inc = incoming.av;
    let mut merged = [inc.introduced, inc.deprecated, inc.obsoleted];
    let mut found_any = false;
    let mut i = 0;
    while i < existing.len() {
        let old = existing[i];
        if old.node.a != incoming.node.a {
            i += 1;
            continue;
        }
        match priority(&old.node).cmp(&priority(&incoming.node)) {
            Ordering::Less => return false,
            Ordering::Greater => {
                existing.remove(i);
                continue;
            }
            Ordering::Equal => {}
        }
        found_any = true;
        let o = old.av;
        if !versions_match(o.introduced, inc.introduced)
            || !versions_match(inc.deprecated, o.deprecated)
            || !versions_match(inc.obsoleted, o.obsoleted)
            || o.unavailable != inc.unavailable
        {
            report(MergeDiag::Mismatch { existing: old.node, incoming: incoming.node });
            existing.remove(i);
            continue;
        }
        let olds = [o.introduced, o.deprecated, o.obsoleted];
        let mut next = merged;
        for (m, o) in next.iter_mut().zip(olds) {
            if m.is_empty() {
                *m = o;
            }
        }
        if let Some(order) = misordered(next) {
            report(MergeDiag::Misordered { node: old.node, order });
            existing.remove(i);
            continue;
        }
        merged = next;
        i += 1;
    }
    let incs = [inc.introduced, inc.deprecated, inc.obsoleted];
    if found_any && merged.iter().zip(incs).all(|(m, x)| m.same(x)) {
        return false;
    }
    match misordered(merged) {
        Some(order) => {
            report(MergeDiag::Misordered { node: incoming.node, order });
            false
        }
        None => true,
    }
}

/// clang `mergeDeclAttributes` for `availability`: a redeclaration with
/// attributes `own` inherits each of `prev`'s (the previous
/// declaration's, inherited ones included) that [`merge`] creates,
/// before its own.
pub fn inherit(
    own: Vec<AvailAttr>,
    prev: &[AvailAttr],
    report: &mut dyn FnMut(MergeDiag),
) -> Vec<AvailAttr> {
    let mut attrs = own;
    for p in prev {
        if merge(&mut attrs, p, report) {
            let at = attrs.iter().position(|a| !a.inherited).unwrap_or(attrs.len());
            attrs.insert(at, AvailAttr { inherited: true, ..*p });
        }
    }
    attrs
}

impl Ast {
    /// `d`'s own `availability` attributes, in order.
    pub fn own_availability_attrs(&self, d: DeclId) -> Vec<AvailAttr> {
        self.lists
            .iter::<AttrId>(self.attrs.of_decl(d))
            .filter_map(|a| {
                let node = *self.attrs.get(a);
                if node.kind != AttrKind::AVAILABILITY {
                    return None;
                }
                let av = Availability::of_list(&self.lists, node.b)?;
                Some(AvailAttr { node, av, inherited: false })
            })
            .collect()
    }

    /// Whether `x` or a declaration before it writes an `availability`
    /// attribute.
    fn chain_writes_availability(&self, x: DeclId) -> bool {
        let mut cur = Some(x);
        for _ in 0..=4096 {
            let Some(c) = cur else { return false };
            if self
                .lists
                .iter::<AttrId>(self.attrs.of_decl(c))
                .any(|a| self.attrs.get(a).kind == AttrKind::AVAILABILITY)
            {
                return true;
            }
            cur = self.prev(c);
        }
        false
    }

    /// The `availability` attributes redeclaration `x` has after clang's
    /// redeclaration merge (its chain replayed from the first
    /// declaration, silently): inherited ones first.
    pub fn chain_availability(&self, x: DeclId) -> Vec<AvailAttr> {
        if !self.attrs.has_kind(AttrKind::AVAILABILITY) || !self.chain_writes_availability(x) {
            return Vec::new();
        }
        let mut chain = vec![x];
        let mut cur = self.prev(x);
        while let Some(p) = cur {
            if chain.len() > 4096 {
                break;
            }
            chain.push(p);
            cur = self.prev(p);
        }
        let mut eff: Vec<AvailAttr> = Vec::new();
        for &c in chain.iter().rev() {
            let own = self.own_availability_attrs(c);
            eff = if eff.is_empty() { own } else { inherit(own, &eff, &mut |_| {}) };
        }
        eff
    }

    /// The pattern whose attributes a variable template specialization
    /// `d` has (clang `InstantiateAttrs` in `BuildVariableInstantiation`):
    /// the primary template's variable or the partial specialization it
    /// was instantiated from; `None` for an explicit specialization or a
    /// specialization not yet instantiated.
    pub fn availability_var_pattern(&self, d: DeclId) -> Option<DeclId> {
        let (_, info) = self.spec_info(d)?;
        if matches!(info.kind, SpecKind::Undeclared | SpecKind::ExplicitSpecialization)
            || info.from == d
        {
            return None;
        }
        Some(info.from)
    }

    /// clang `CheckAvailability` of one attribute for the target
    /// ([`Ast::availability_target`]): the result and the text after
    /// the name in a diagnostic about a use.
    pub fn check_availability(&self, a: &AvailAttr) -> (AvailResult, String) {
        let Some((platform, target)) = self.availability_target else {
            return (AvailResult::Available, String::new());
        };
        let name = self.symbols().as_str(Symbol::from_index(a.node.a));
        if target.is_empty() || platform != name {
            return (AvailResult::Available, String::new());
        }
        let pretty = pretty_platform(name).unwrap_or(name);
        let hint =
            a.av.message
                .map(|m| self.symbols().as_str(m))
                .filter(|m| !m.is_empty())
                .map_or_else(String::new, |m| format!(" - {m}"));
        let av = a.av;
        if av.unavailable {
            return (AvailResult::Unavailable, format!("not available on {pretty}{hint}"));
        }
        if !av.introduced.is_empty() && target.cmp_key(av.introduced).is_lt() {
            // clang appends the triple's environment name (`android`).
            let text = format!("introduced in {pretty} {} android{hint}", av.introduced);
            let r =
                if av.strict { AvailResult::Unavailable } else { AvailResult::NotYetIntroduced };
            return (r, text);
        }
        if !av.obsoleted.is_empty() && !target.cmp_key(av.obsoleted).is_lt() {
            return (
                AvailResult::Unavailable,
                format!("obsoleted in {pretty} {}{hint}", av.obsoleted),
            );
        }
        if !av.deprecated.is_empty() && !target.cmp_key(av.deprecated).is_lt() {
            let text = format!("first deprecated in {pretty} {}{hint}", av.deprecated);
            return (AvailResult::Deprecated, text);
        }
        (AvailResult::Available, String::new())
    }

    /// The `availability` half of clang `Decl::isWeakImported`: `d`, a
    /// variable or function, is declared with an `availability`
    /// attribute for the target that introduces it after the target's
    /// version (not `strict`), on any of its declarations (the latest's
    /// attributes after the redeclaration merge) or, for a specialization
    /// without attributes of its own, its pattern's. A variable some
    /// declaration of which defines it is not (clang
    /// `canBeWeakImported`); the caller checks a function's definition.
    pub fn availability_weak_imported(&self, d: DeclId) -> bool {
        if self.availability_target.is_none() || !self.attrs.has_kind(AttrKind::AVAILABILITY) {
            return false;
        }
        let is_var = self.decls.var(d).is_some();
        if !is_var && self.decls.function(d).is_none() {
            return false;
        }
        // A specialization under an explicit instantiation declaration
        // is not a definition (clang `isThisDeclarationADefinition` is
        // `DeclarationOnly`), though it has no `extern`.
        if is_var
            && self.governing_explicit_inst_kind(d)
                != Some(SpecKind::ExplicitInstantiationDeclaration)
            && self.redecls_of(d).any(|r| self.is_var_definition(r))
        {
            return false;
        }
        let mut cur = d;
        for _ in 0..64 {
            let attrs = self.chain_availability(self.latest(cur));
            if !attrs.is_empty() {
                return attrs
                    .iter()
                    .any(|a| self.check_availability(a).0 == AvailResult::NotYetIntroduced);
            }
            let next = if is_var {
                self.availability_var_pattern(cur)
            } else {
                self.instantiated_from(self.first(cur))
            };
            match next {
                Some(p) if p != cur => cur = p,
                _ => return false,
            }
        }
        false
    }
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
