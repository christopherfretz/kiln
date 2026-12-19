//! Typed physical source locations for diagnostics, unaffected by `#line`
//! directives (`spec/diag.md` §10.5, `spec/driver.md`).

use kiln_snap::Snap;
use kiln_source::{ExpansionInfo, ExpansionKind, FileId, FileOrigin, Loc, SourceManager};

use crate::attribution::Spelling;
use crate::layout;

/// A physical byte position in a source buffer, unaffected by `#line`
/// directives.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Snap)]
pub struct PhysicalLoc {
    /// The physical buffer's id in the run's [`SourceManager`].
    pub file: FileId,
    /// The buffer's physical path (as loaded; never rewritten by `#line`).
    pub path: String,
    /// 0-based byte offset in `file`.
    pub offset: u32,
}

/// Macro expansion provenance for a diagnostic located inside a macro
/// expansion.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Snap)]
pub struct MacroChain {
    /// Physical location where the token's characters were spelled, or `None`
    /// when synthesized in a non-physical buffer (such as `<built-in>` for a
    /// `-D` macro or `<scratch space>` for `##`, `#`, or `_Pragma`).
    pub spelling: Option<PhysicalLoc>,
    /// Physical expansion sites ordered innermost to outermost
    /// (**outermost last**).
    pub expansions: Vec<PhysicalLoc>,
}

impl MacroChain {
    /// The outermost physical expansion site, if any.
    pub fn outermost(&self) -> Option<&PhysicalLoc> {
        self.expansions.last()
    }
}

/// Typed physical location of a diagnostic or note, independent of `#line`
/// directives and explicit about absent, built-in, and ambiguous sites.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Snap)]
pub enum Physical {
    /// A unique physical source position, with its macro expansion chain when
    /// the diagnostic originated inside a macro expansion.
    Known {
        /// Primary physical file, path, and 0-based byte offset. For a macro
        /// expansion, this is the caret's physical file location (where the
        /// argument was written for a macro-argument token, or the outermost
        /// invocation site otherwise).
        loc: PhysicalLoc,
        /// Macro spelling and expansion chain (outermost last) when the
        /// diagnostic originated inside a macro expansion; `None` for direct
        /// file locations and `#embed`.
        macro_chain: Option<MacroChain>,
    },
    /// Originated in a compiler-synthesized buffer with no physical source
    /// file (`<built-in>`, `<command line>` `-D`/`-U`, predefines, `<stdin>`,
    /// or a scratch buffer with no physical expansion site).
    Builtin,
    /// No physical location is available (`Loc::INVALID`, unknown location, or
    /// a lazy PCH/BMI buffer whose source text is unavailable).
    NoLocation,
    /// Multiple physical candidate sites exist without a unique physical
    /// location (for example, a scratch-spelled expansion whose endpoints span
    /// distinct physical files).
    Ambiguous {
        /// Distinct physical candidate sites, in deterministic order.
        candidates: Vec<PhysicalLoc>,
    },
}

impl Physical {
    /// The primary [`PhysicalLoc`] when this is [`Physical::Known`], else
    /// `None`.
    pub fn loc(&self) -> Option<&PhysicalLoc> {
        match self {
            Physical::Known { loc, .. } => Some(loc),
            Physical::Builtin | Physical::NoLocation | Physical::Ambiguous { .. } => None,
        }
    }

    /// The [`MacroChain`] when this is [`Physical::Known`] inside a macro
    /// expansion, else `None`.
    pub fn macro_chain(&self) -> Option<&MacroChain> {
        match self {
            Physical::Known { macro_chain, .. } => macro_chain.as_ref(),
            Physical::Builtin | Physical::NoLocation | Physical::Ambiguous { .. } => None,
        }
    }
}

/// Classification of a resolved file location (`!loc.is_macro()`).
enum FileClass {
    Physical(PhysicalLoc),
    Builtin,
    Scratch,
    Unavailable,
}

/// True for synthetic compiler virtual buffer names such as `<built-in>`,
/// `<command line>`, `<stdin>`, `<designator>`, and `<dump>`.
fn is_builtin_virtual_name(name: &str) -> bool {
    name.starts_with('<') && name.ends_with('>')
}

fn classify_file_loc(sm: &SourceManager, loc: Loc) -> FileClass {
    if !loc.is_file() {
        return FileClass::Unavailable;
    }
    let Some((file, offset)) = sm.offset_of(loc) else {
        return FileClass::Unavailable;
    };
    if sm.file_origin(file) == FileOrigin::Virtual {
        let name = sm.file_name(file);
        if name == layout::SCRATCH_BUFFER_NAME {
            return FileClass::Scratch;
        }
        if is_builtin_virtual_name(name) {
            return FileClass::Builtin;
        }
    }
    if !sm.file_matches_disk(file) {
        return FileClass::Unavailable;
    }
    FileClass::Physical(PhysicalLoc { file, path: sm.file_name(file).to_owned(), offset })
}

/// Collects physical expansion sites from innermost to outermost (outermost
/// last), with each site appearing at most once.
///
/// Each recursive call walks `.expansion.lo` only up to the first entry already
/// in `visited` (stopping at the join with an enclosing expansion chain). For a
/// [`ExpansionKind::MacroArg`] on `chain`, any bare forwarded parameter whose
/// immediate target entry is already in `visited` (for example `TWICE(x)`
/// forwarding `x` to `ID(x)`, or `WNEG(x)` forwarding `x` to `ID(NEG(x))`) is
/// peeled without emitting its parameter slot, while any unvisited intermediate
/// macro expansion (for example `NEG` in `WNEG(x) = ID(NEG(x))`, `PAREN` in
/// `WRAPP(x) = ID(PAREN(x))`, or `NEG` in `TWICE(NEG(bad))`) is collected
/// innermost-first up to the join.
fn collect_expansions(
    sm: &SourceManager,
    loc: Loc,
    visited: &mut Vec<Loc>,
    out: &mut Vec<PhysicalLoc>,
) {
    let mut chain: Vec<(Loc, ExpansionInfo)> = Vec::new();
    let mut cur = loc;
    while cur.is_macro() {
        let Some(e) = sm.expansion_info(cur) else { break };
        if visited.contains(&e.base) {
            break;
        }
        visited.push(e.base);
        chain.push((cur, e));
        cur = e.expansion.lo;
    }

    for &(arg_loc, e) in &chain {
        if e.kind == ExpansionKind::MacroArg {
            let mut arg_spell = sm.immediate_spelling_loc(arg_loc);
            while arg_spell.is_macro() {
                let Some(ae) = sm.expansion_info(arg_spell) else { break };
                if ae.kind == ExpansionKind::MacroArg
                    && sm
                        .expansion_info(ae.expansion.lo)
                        .is_some_and(|target| visited.contains(&target.base))
                {
                    visited.push(ae.base);
                    arg_spell = sm.immediate_spelling_loc(arg_spell);
                    continue;
                }
                collect_expansions(sm, arg_spell, visited, out);
                break;
            }
        }
    }

    for (_, e) in chain {
        if let FileClass::Physical(p) = classify_file_loc(sm, sm.spelling_loc(e.expansion.lo))
            && !out.contains(&p)
        {
            out.push(p);
        }
    }
}

/// Resolves `loc` in `sm` to its typed [`Physical`] location, independent of
/// `#line` directives.
pub fn physical_loc(sm: &SourceManager, loc: Loc) -> Physical {
    physical_parts(sm, loc).physical
}

/// [`physical_loc`] with the token's spelling and its expansion chain kept
/// whatever the variant (WP-5447): an `Ambiguous` or built-in location
/// keeps them, and the spelling says `Builtin` or `Scratch`.
pub(crate) struct PhysicalParts {
    pub physical: Physical,
    pub spelling: Spelling,
    pub expansions: Vec<PhysicalLoc>,
}

fn spelling_of(class: &FileClass) -> Spelling {
    match class {
        FileClass::Physical(p) => Spelling::File(p.clone()),
        FileClass::Builtin => Spelling::Builtin,
        FileClass::Scratch => Spelling::Scratch,
        FileClass::Unavailable => Spelling::NoLocation,
    }
}

/// The parts of `loc`'s typed location ([`PhysicalParts`]).
pub(crate) fn physical_parts(sm: &SourceManager, loc: Loc) -> PhysicalParts {
    let parts = |physical, spelling| PhysicalParts { physical, spelling, expansions: Vec::new() };
    if !loc.is_valid() {
        return parts(Physical::NoLocation, Spelling::NoLocation);
    }
    if !loc.is_macro() {
        let class = classify_file_loc(sm, loc);
        let spelling = spelling_of(&class);
        return match class {
            FileClass::Physical(loc) => parts(Physical::Known { loc, macro_chain: None }, spelling),
            FileClass::Builtin | FileClass::Scratch => parts(Physical::Builtin, spelling),
            FileClass::Unavailable => parts(Physical::NoLocation, spelling),
        };
    }

    let Some(first_info) = sm.expansion_info(loc) else {
        return parts(Physical::NoLocation, Spelling::NoLocation);
    };

    // `#embed` bytes map to the directive's `#` with no macro expansion chain.
    if first_info.kind == ExpansionKind::Embed {
        let class = classify_file_loc(sm, layout::file_loc(sm, loc));
        let spelling = spelling_of(&class);
        return match class {
            FileClass::Physical(loc) => parts(Physical::Known { loc, macro_chain: None }, spelling),
            FileClass::Builtin | FileClass::Scratch => parts(Physical::Builtin, spelling),
            FileClass::Unavailable => parts(Physical::NoLocation, spelling),
        };
    }

    let spelling_class = classify_file_loc(sm, sm.spelling_loc(loc));
    let token_spelling = spelling_of(&spelling_class);

    let mut expansions = Vec::new();
    let mut visited = Vec::new();
    collect_expansions(sm, loc, &mut visited, &mut expansions);

    // A scratch-spelled expansion (e.g. `##` token paste) whose endpoints
    // resolve to distinct physical files has no single physical file.
    if matches!(spelling_class, FileClass::Scratch) {
        let lo_exp = classify_file_loc(sm, sm.expansion_loc(first_info.expansion.lo));
        let hi_exp = classify_file_loc(sm, sm.expansion_loc(first_info.expansion.hi));
        if let (FileClass::Physical(a), FileClass::Physical(b)) = (lo_exp, hi_exp)
            && a.file != b.file
        {
            return PhysicalParts {
                physical: Physical::Ambiguous { candidates: vec![a, b] },
                spelling: token_spelling,
                expansions,
            };
        }
    }

    let spelling = match &spelling_class {
        FileClass::Physical(p) => Some(p.clone()),
        FileClass::Builtin | FileClass::Scratch | FileClass::Unavailable => None,
    };

    let primary_class = classify_file_loc(sm, layout::file_loc(sm, loc));
    let primary = match &primary_class {
        FileClass::Physical(p) => Some(p.clone()),
        FileClass::Builtin | FileClass::Scratch | FileClass::Unavailable => {
            expansions.last().cloned()
        }
    };

    let physical = match primary {
        Some(loc) => {
            let macro_chain = if spelling.is_some() || !expansions.is_empty() {
                Some(MacroChain { spelling, expansions: expansions.clone() })
            } else {
                None
            };
            Physical::Known { loc, macro_chain }
        }
        None => match (primary_class, spelling_class) {
            (FileClass::Builtin | FileClass::Scratch, _)
            | (_, FileClass::Builtin | FileClass::Scratch) => Physical::Builtin,
            _ => Physical::NoLocation,
        },
    };
    PhysicalParts { physical, spelling: token_spelling, expansions }
}
