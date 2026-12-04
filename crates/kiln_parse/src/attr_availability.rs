//! The arguments of clang's `availability` attribute (WP-4306): clang's
//! `ParseAvailabilityAttribute` and `ParseVersionTuple`, with their
//! diagnostics (spec/parse.md §6.2).
//!
//! `availability(platform, change, ...)`: each change is `strict`,
//! `unavailable`, `introduced=V`, `deprecated=V`, `obsoleted=V` (`V` a
//! version `major[.minor[.subminor]]`, `_` or `.` separated, or `NA` for
//! `introduced` and `deprecated`), `replacement="s"`, `environment=id`,
//! or `message="s"`, which ends the list. An error drops the attribute;
//! the parsed form is one [`AttrArg::Availability`].

use kiln_ast::availability::{Availability, Version, canonical_platform};
use kiln_diag::DiagId;
use kiln_lex::{Punct, TokKind};
use kiln_sema::decl::AttrArg;
use kiln_source::Loc;

use crate::parser::{Parser, quote};

/// The written `introduced`, `deprecated` and `obsoleted` changes (clang
/// `AvailabilityChange`): the keyword's location and the version.
type Changes = [Option<(Loc, Version)>; 3];

impl Parser<'_, '_> {
    /// The argument clause of `availability` after its `(` at `open`
    /// (clang `ParseAvailabilityAttribute`). `None`, the attribute
    /// dropped, after a syntax error; the clause has then been skipped
    /// through its `)`.
    pub(crate) fn parse_availability_args(&mut self, open: Loc) -> Option<Vec<AttrArg>> {
        let Some(written) = self.ident() else {
            self.error_here(DiagId::parse_availability_expected_platform);
            self.skip_until(&[Punct::RParen], true, true);
            return None;
        };
        let platform_loc = self.bump().span.lo;
        let text = self.s.ast.symbols().as_str(written).to_owned();
        // clang warns on `xros` at once (and keeps the name); every
        // other spelling is canonicalized (`macosx` is `macos`).
        let platform = if text.contains("xros") || text.contains("xrOS") {
            let d = self
                .s
                .diag(DiagId::sema_availability_unknown_platform, platform_loc)
                .arg(format!("'{text}'"));
            self.emit(d);
            written
        } else {
            self.s.ast.symbols().intern(canonical_platform(&text))
        };
        if self.expect(Punct::Comma).is_none() {
            self.skip_until(&[Punct::RParen], true, true);
            return None;
        }
        let swift = text == "swift";
        let mut av = Availability::default();
        let mut changes: Changes = [None; 3];
        let (mut unavailable, mut strict, mut env): (Option<Loc>, Option<Loc>, Option<Loc>) =
            (None, None, None);
        loop {
            let Some(kw) = self.ident() else {
                self.error_here(DiagId::parse_availability_expected_change);
                self.skip_until(&[Punct::RParen], true, true);
                return None;
            };
            let kw_loc = self.bump().span.lo;
            let k = self.s.ast.symbols().as_str(kw).to_owned();
            let quoted = format!("'{k}'");
            let flag = match k.as_str() {
                "strict" => Some(&mut strict),
                "unavailable" => Some(&mut unavailable),
                _ => None,
            };
            if let Some(slot) = flag {
                if slot.is_some() {
                    self.availability_redundant(kw_loc, &quoted);
                }
                *slot = Some(kw_loc);
            } else if k == "deprecated" && swift {
                // clang: Swift deprecates for every version (a fake one).
                if changes[1].is_some() {
                    self.availability_redundant(kw_loc, &quoted);
                }
                changes[1] = Some((kw_loc, Version { major: 1, minor: None, subminor: None }));
            } else {
                match self.parse_availability_value(
                    &k,
                    kw_loc,
                    &mut av,
                    &mut changes,
                    &mut unavailable,
                    &mut env,
                ) {
                    None => {
                        self.skip_until(&[Punct::RParen], true, true);
                        return None;
                    }
                    // clang: the message ends the list.
                    Some(true) => break,
                    Some(false) => {}
                }
            }
            if self.eat(Punct::Comma).is_none() {
                break;
            }
        }
        if !self.at(Punct::RParen) {
            self.expect_closing(Punct::RParen, Punct::LParen, open);
            return None;
        }
        self.bump();
        // clang: `unavailable` overrides the versions, once warned.
        if let Some(at) = unavailable {
            if changes.iter().any(Option::is_some) {
                self.emit(self.s.diag(DiagId::parse_availability_and_unavailable, at));
            }
            changes = [None; 3];
        }
        // clang's `handleAvailabilityAttr`: an environment is HLSL's; the
        // attribute still applies, without it.
        if let Some(at) = env {
            self.s.error(DiagId::sema_availability_environment, at);
        }
        let version = |c: Option<(Loc, Version)>| c.map_or(Version::default(), |(_, v)| v);
        av.introduced = version(changes[0]);
        av.deprecated = version(changes[1]);
        av.obsoleted = version(changes[2]);
        av.unavailable = unavailable.is_some();
        av.strict = strict.is_some();
        let list = av.push(&mut self.s.ast.lists);
        Some(vec![AttrArg::Availability(platform, platform_loc, list)])
    }

    /// The value of a `keyword=` change (`message`, `replacement`,
    /// `environment` or a version change): `Some(true)` after `message`,
    /// which ends the list, `None` after an error (the caller skips the
    /// clause).
    fn parse_availability_value(
        &mut self,
        k: &str,
        kw_loc: Loc,
        av: &mut Availability,
        changes: &mut Changes,
        unavailable: &mut Option<Loc>,
        env: &mut Option<Loc>,
    ) -> Option<bool> {
        let quoted = format!("'{k}'");
        if k == "environment" && env.is_some() {
            self.availability_redundant(kw_loc, &quoted);
        }
        if self.eat(Punct::Equal).is_none() {
            let d = self
                .s
                .diag(DiagId::parse_expected_after, self.loc())
                .arg(quoted)
                .arg(quote(Punct::Equal));
            self.emit(d);
            return None;
        }
        match k {
            "message" | "replacement" => {
                if !self.at_string() {
                    self.error_here(DiagId::parse_availability_expected_message);
                    return None;
                }
                let e = self.parse_string_literal(true);
                let text = e.and_then(|e| self.s.availability_text(e));
                if k == "message" {
                    av.message = text;
                    return Some(true);
                }
                av.replacement = text;
            }
            "environment" => {
                if self.ident().is_none() {
                    self.error_here(DiagId::parse_availability_expected_environment);
                    return None;
                }
                *env = Some(self.bump().span.lo);
            }
            _ => {
                if !self.parse_availability_change(k, kw_loc, changes, unavailable) {
                    return None;
                }
            }
        }
        Some(false)
    }

    /// One `keyword=` change whose `=` was taken: `NA` for `introduced`
    /// (unavailable) and `deprecated` (ignored), else a version, recorded
    /// for `introduced`, `deprecated` and `obsoleted` and an error for any
    /// other keyword. False after a version error.
    fn parse_availability_change(
        &mut self,
        k: &str,
        kw_loc: Loc,
        changes: &mut Changes,
        unavailable: &mut Option<Loc>,
    ) -> bool {
        let index = match k {
            "introduced" => Some(0),
            "deprecated" => Some(1),
            "obsoleted" => Some(2),
            _ => None,
        };
        if matches!(index, Some(0 | 1))
            && let Some(id) = self.ident()
            && self.s.ast.symbols().as_str(id) == "NA"
        {
            self.bump();
            if index == Some(0) {
                *unavailable = Some(kw_loc);
            }
            return true;
        }
        let Some(v) = self.parse_version_tuple() else { return false };
        if v.is_empty() {
            // clang: `0.0.0` passes the zero check but is no version; the
            // attribute is dropped silently.
            return false;
        }
        let quoted = format!("'{k}'");
        if let Some(i) = index {
            if changes[i].is_some() {
                self.availability_redundant(kw_loc, &quoted);
            }
            changes[i] = Some((kw_loc, v));
        } else {
            let d = self.s.diag(DiagId::parse_availability_unknown_change, kw_loc).arg(quoted);
            self.emit(d);
        }
        true
    }

    fn availability_redundant(&mut self, at: Loc, quoted: &str) {
        let d = self.s.diag(DiagId::parse_availability_redundant, at).arg(quoted.to_owned());
        self.emit(d);
    }

    /// clang `ParseVersionTuple`: a version spelled as one numeric token,
    /// `major[.minor[.subminor]]` with `.` or `_` separators. `None` after
    /// an error (the token is skipped to the next `,` or `)` when it is
    /// not a version; a zero version is reported at the token after it).
    fn parse_version_tuple(&mut self) -> Option<Version> {
        let t = self.tok();
        let bad = |p: &mut Self| {
            p.error_here(DiagId::parse_availability_expected_version);
            p.skip_until(&[Punct::Comma, Punct::RParen], true, false);
            None
        };
        if t.kind != TokKind::PpNumber {
            return bad(self);
        }
        let sp = self.spelling_of(&t);
        let b = sp.as_bytes();
        // One component: its digits (clang's unsigned arithmetic wraps).
        let digits = |from: usize| {
            let mut i = from;
            let mut v: u32 = 0;
            while i < b.len() && b[i].is_ascii_digit() {
                v = v.wrapping_mul(10).wrapping_add(u32::from(b[i] - b'0'));
                i += 1;
            }
            (v, i)
        };
        let sep = |c: u8| c == b'.' || c == b'_';
        // clang keeps 31 bits of the minor and subminor components.
        let low31 = |v: u32| v & 0x7fff_ffff;
        let (major, after_major) = digits(0);
        if after_major == 0 {
            return bad(self);
        }
        let mut v = Version { major, minor: None, subminor: None };
        if after_major < b.len() {
            if !sep(b[after_major]) || after_major + 1 == b.len() {
                return bad(self);
            }
            let (minor, after_minor) = digits(after_major + 1);
            v.minor = Some(low31(minor));
            if after_minor < b.len() {
                if !sep(b[after_minor]) {
                    return bad(self);
                }
                if b[after_major] != b[after_minor] {
                    self.emit(self.s.diag(DiagId::parse_availability_separators, t.span.lo));
                }
                let (sub, after_sub) = digits(after_minor + 1);
                if after_sub != b.len() {
                    return bad(self);
                }
                v.subminor = Some(low31(sub));
            }
        }
        self.bump();
        if v.subminor.is_none() && v.is_empty() {
            self.error_here(DiagId::parse_availability_zero_version);
            return None;
        }
        Some(v)
    }
}
