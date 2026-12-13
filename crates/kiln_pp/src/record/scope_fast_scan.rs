//! Fast zero-interning byte scanner and compact symbol-indexed tracker for
//! skipped conditional arm scope neutrality and live conditional scope-macro
//! hazards (spec/pp.md "Preprocessing record", WP-5217).

use kiln_lex::{Interner, LexOptions};
use kiln_source::fx::FxHashMap;
use kiln_source::{Loc, Span};

use super::scope_neutrality::{
    BranchState, CondScopeMacro, CondScopeMacroKind, NestedCond, ScanResult, ScopeNeutrality,
    fold_nested_cond,
};
use super::{CondIx, Conditional};
use crate::macros::SymMap;

/// Packed conditional macro alteration entry (8 bytes):
/// - bits 32..64: `chain` (`CondIx`)
/// - bits 30..32: `CondScopeMacroKind` (0 = `SkippedScopeDef`, 1 = `SkippedRedefOrUndef`, 2 = `LiveScopeChange`)
/// - bit  29:     `function_like`
/// - bits  0..29: `arm` (`CondIx`; fits in 28-bit `IX_MASK`)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PackedCondMacro(u64);

const ARM_MASK: u64 = (1u64 << 29) - 1;
const FN_LIKE_BIT: u64 = 1u64 << 29;
const KIND_SHIFT: u32 = 30;
const KIND_MASK: u64 = 3u64 << KIND_SHIFT;

impl PackedCondMacro {
    #[inline]
    pub(crate) fn new(
        chain: CondIx,
        arm: CondIx,
        kind: CondScopeMacroKind,
        function_like: bool,
    ) -> Self {
        let k = match kind {
            CondScopeMacroKind::SkippedScopeDef => 0u64,
            CondScopeMacroKind::SkippedRedefOrUndef => 1u64,
            CondScopeMacroKind::LiveScopeChange => 2u64,
        };
        let fn_bit = if function_like { FN_LIKE_BIT } else { 0 };
        let c = u64::from(u32::try_from(chain.index()).unwrap_or(u32::MAX));
        let a = u64::from(u32::try_from(arm.index()).unwrap_or(u32::MAX)) & ARM_MASK;
        Self((c << 32) | (k << KIND_SHIFT) | fn_bit | a)
    }

    #[inline]
    pub(crate) fn chain(self) -> CondIx {
        CondIx::from_index((self.0 >> 32) as usize)
    }

    #[inline]
    pub(crate) fn arm(self) -> CondIx {
        CondIx::from_index((self.0 & ARM_MASK) as usize)
    }

    #[inline]
    pub(crate) fn kind(self) -> CondScopeMacroKind {
        match (self.0 & KIND_MASK) >> KIND_SHIFT {
            0 => CondScopeMacroKind::SkippedScopeDef,
            1 => CondScopeMacroKind::SkippedRedefOrUndef,
            _ => CondScopeMacroKind::LiveScopeChange,
        }
    }

    #[inline]
    pub(crate) fn function_like(self) -> bool {
        (self.0 & FN_LIKE_BIT) != 0
    }

    #[inline]
    fn same_key(self, other: Self) -> bool {
        (self.0 & !FN_LIKE_BIT) == (other.0 & !FN_LIKE_BIT)
    }

    #[inline]
    fn clear_fn_like(self) -> Self {
        Self(self.0 & !FN_LIKE_BIT)
    }
}

/// Inline single-entry list of [`PackedCondMacro`] (16 bytes, zero heap
/// allocation for the common single-entry case; WP-5217).
#[derive(Clone, Debug)]
pub(crate) struct CondMacroEntries {
    first: PackedCondMacro,
    #[allow(clippy::box_collection, reason = "keeps single-entry inline struct at 16 bytes")]
    extra: Option<Box<Vec<PackedCondMacro>>>,
}

impl CondMacroEntries {
    #[inline]
    pub(crate) fn new(first: PackedCondMacro) -> Self {
        Self { first, extra: None }
    }

    pub(crate) fn push(&mut self, entry: PackedCondMacro) {
        if self.first.same_key(entry) {
            if !entry.function_like() {
                self.first = self.first.clear_fn_like();
            }
            return;
        }
        if let Some(extra) = self.extra.as_deref_mut() {
            if let Some(existing) = extra.iter_mut().find(|e| e.same_key(entry)) {
                if !entry.function_like() {
                    *existing = existing.clear_fn_like();
                }
                return;
            }
            extra.push(entry);
        } else {
            self.extra = Some(Box::new(vec![entry]));
        }
    }

    pub(crate) fn extend_from(&mut self, other: CondMacroEntries) {
        self.push(other.first);
        if let Some(extra) = other.extra {
            for e in *extra {
                self.push(e);
            }
        }
    }

    /// Retains entries matching `keep`. Returns `true` if no entries remain.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(PackedCondMacro) -> bool) -> bool {
        let keep_first = keep(self.first);
        if let Some(extra) = self.extra.as_deref_mut() {
            extra.retain(|&e| keep(e));
            if !keep_first {
                if extra.is_empty() {
                    self.extra = None;
                    return true;
                }
                self.first = extra.remove(0);
            }
            if extra.is_empty() {
                self.extra = None;
            }
            false
        } else {
            !keep_first
        }
    }

    #[inline]
    pub(crate) fn for_each(&self, mut f: impl FnMut(PackedCondMacro)) {
        f(self.first);
        if let Some(extra) = self.extra.as_deref() {
            for &e in extra {
                f(e);
            }
        }
    }

    #[inline]
    pub(crate) fn for_each_rev(&self, mut f: impl FnMut(PackedCondMacro)) {
        if let Some(extra) = self.extra.as_deref() {
            for &e in extra.iter().rev() {
                f(e);
            }
        }
        f(self.first);
    }
}

/// Compact `Preprocessor`-owned scratch state for conditional scope-macro
/// tracking and skipped-arm scanning (boxed on `Preprocessor` so disabled
/// recording pays 8 bytes; WP-5217).
#[derive(Default)]
pub(crate) struct ScopeMacroTracker {
    /// Bitset of symbols in `cond_macro_entries`.
    pub(crate) cond_macro_bits: Vec<u64>,
    /// Bitset of symbols with at least one `SkippedScopeDef` entry.
    pub(crate) skipped_scope_def_bits: Vec<u64>,
    /// Bitset of conditional symbols verified non-hazardous for repeat live expansions.
    pub(crate) checked_safe_bits: Vec<u64>,
    /// Bitset of symbols currently defined as scope-hazardous in `Preprocessor::macros`.
    pub(crate) live_hazardous_bits: Vec<u64>,
    /// Bitset of symbols referenced inside any live macro body (for transitive propagation).
    pub(crate) macro_body_ref_bits: Vec<u64>,
    /// Bitset of symbols referenced inside macro bodies cached as non-hazardous
    /// in `live_macro_scope_cache`.
    pub(crate) cached_dep_bits: Vec<u64>,
    /// Conditional `#define`/`#undef`/`#pragma pop_macro` entries by interned symbol.
    pub(crate) cond_macro_entries: SymMap<CondMacroEntries>,
    /// Lazily cached `macro_def_is_scope_hazardous` results for live macros.
    pub(crate) live_macro_scope_cache: SymMap<bool>,
    /// Currently live scope-hazardous macros (`name -> function_like`).
    pub(crate) live_hazardous_names: FxHashMap<Box<str>, bool>,
    /// Known `SkippedScopeDef` names (`name -> function_like`).
    pub(crate) skipped_scope_def_names: FxHashMap<Box<str>, bool>,
    /// First-byte ASCII bitmask (bytes 0..128) of `live_hazardous_names` and
    /// `skipped_scope_def_names` for a 1-instruction skip in the fast byte scanner.
    pub(crate) haz_first_bytes: [u64; 2],
    /// Skipped conditional macro names not yet interned in `Preprocessor::interner`.
    pub(crate) uninterned_cond_macros: FxHashMap<Box<str>, CondMacroEntries>,
    /// Count of `SkippedScopeDef` entries currently sitting in `uninterned_cond_macros`.
    pub(crate) uninterned_skipped_scope_defs: u32,
    /// High-water mark of `interner.len()` already synced against `uninterned_cond_macros`.
    pub(crate) synced_interner_len: u32,
    /// Fallback private interner used only when a skipped arm hits trigraphs/UCNs.
    pub(crate) fallback_interner: Option<Interner>,
    /// Cached `fallback_interner` -> `main_interner` symbol map for fallback path.
    pub(crate) fallback_main_sym: Vec<u32>,
}

#[inline]
pub(crate) fn mark_first_byte(mask: &mut [u64; 2], b: u8) {
    if b < 128 {
        mask[(b >> 6) as usize] |= 1u64 << (b & 63);
    }
}

#[inline]
fn first_byte_marked(mask: [u64; 2], b: u8) -> bool {
    b < 128 && ((mask[(b >> 6) as usize] >> (b & 63)) & 1) != 0
}

impl ScopeMacroTracker {
    pub(crate) fn clear(&mut self) {
        self.cond_macro_bits.clear();
        self.skipped_scope_def_bits.clear();
        self.checked_safe_bits.clear();
        self.live_hazardous_bits.clear();
        self.macro_body_ref_bits.clear();
        self.cached_dep_bits.clear();
        self.cond_macro_entries.clear();
        self.live_macro_scope_cache.clear();
        self.live_hazardous_names.clear();
        self.skipped_scope_def_names.clear();
        self.haz_first_bytes = [0, 0];
        self.uninterned_cond_macros.clear();
        self.uninterned_skipped_scope_defs = 0;
        self.synced_interner_len = 0;
    }

    pub(crate) fn record_live_hazardous_name(&mut self, name: &str, function_like: bool) {
        if let Some(&b) = name.as_bytes().first() {
            mark_first_byte(&mut self.haz_first_bytes, b);
        }
        self.live_hazardous_names.insert(name.into(), function_like);
    }

    pub(crate) fn remove_live_hazardous_name(&mut self, name: &str) {
        if self.live_hazardous_names.remove(name).is_some() {
            self.rebuild_haz_first_bytes();
        }
    }

    pub(crate) fn record_skipped_scope_def_name(&mut self, name: &str, function_like: bool) {
        if let Some(&b) = name.as_bytes().first() {
            mark_first_byte(&mut self.haz_first_bytes, b);
        }
        if let Some(prev) = self.skipped_scope_def_names.get_mut(name) {
            if !function_like {
                *prev = false;
            }
        } else {
            self.skipped_scope_def_names.insert(name.into(), function_like);
        }
    }

    pub(crate) fn rebuild_haz_first_bytes(&mut self) {
        let mut mask = [0u64; 2];
        for name in self.live_hazardous_names.keys().chain(self.skipped_scope_def_names.keys()) {
            if let Some(&b) = name.as_bytes().first() {
                mark_first_byte(&mut mask, b);
            }
        }
        self.haz_first_bytes = mask;
    }
}

/// Fast zero-interning byte scan of a skipped conditional arm (`bytes` =
/// `&sm.text(file).as_bytes()[lo..hi]`). Returns `None` if the slice contains
/// trigraphs (when enabled), UCNs, non-ASCII identifiers, or line-spliced
/// identifiers so the caller can fall back to the full lexer scan.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn fast_scan_skipped_arm(
    bytes: &[u8],
    base: Loc,
    lo: u32,
    lex_opts: LexOptions,
    chain_ix: CondIx,
    arm_ix: CondIx,
    dead_rows: &[(CondIx, &Conditional)],
    live_hazardous_names: &FxHashMap<Box<str>, bool>,
    skipped_scope_def_names: &FxHashMap<Box<str>, bool>,
    mut haz_first_bytes: [u64; 2],
) -> Option<ScanResult> {
    if lex_opts.trigraphs && bytes.windows(2).any(|w| w == b"??") {
        return None;
    }

    let mut cur_branch = BranchState::default();
    let mut outer_branches: Vec<BranchState> = Vec::new();
    let mut cond_stack: Vec<NestedCond> = Vec::new();
    let mut arm_results: Vec<(CondIx, ScopeNeutrality)> = Vec::new();
    let mut dead_cursor = 0usize;
    let mut local_hazardous: Vec<Box<str>> = Vec::new();
    let mut new_macros: Vec<CondScopeMacro> = Vec::new();
    let mut lex_hazard = false;
    let mut at_sol = true;
    let mut prev_member_op = false;
    let mut i = 0usize;
    let len = bytes.len();

    let mut next_dead = |hash: Loc| -> Option<CondIx> {
        while dead_cursor < dead_rows.len() && dead_rows[dead_cursor].1.hash < hash {
            dead_cursor += 1;
        }
        if dead_cursor < dead_rows.len() && dead_rows[dead_cursor].1.hash == hash {
            let ix = dead_rows[dead_cursor].0;
            dead_cursor += 1;
            Some(ix)
        } else {
            None
        }
    };

    while i < len {
        let b = bytes[i];
        match b {
            b' ' | b'\t' | 0x0b | 0x0c => {
                i += 1;
            }
            b'\n' => {
                at_sol = true;
                i += 1;
            }
            b'\r' => {
                at_sol = true;
                i += if bytes.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
            }
            b'\\' => {
                if let Some(next_i) = skip_line_splice(bytes, i) {
                    i = next_i;
                } else {
                    return None;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i = skip_line_comment(bytes, i + 2);
                at_sol = true;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                if let Some(next_i) = skip_block_comment(bytes, i + 2) {
                    i = next_i;
                } else {
                    lex_hazard = true;
                    break;
                }
            }
            b'#' if at_sol => {
                let hash_loc = base.with_offset(lo + u32::try_from(i).ok()?);
                i += 1;
                prev_member_op = false;
                if !handle_fast_directive(
                    bytes,
                    &mut i,
                    hash_loc,
                    lex_opts.digraphs,
                    chain_ix,
                    arm_ix,
                    &mut next_dead,
                    &mut cur_branch,
                    &mut outer_branches,
                    &mut cond_stack,
                    &mut arm_results,
                    live_hazardous_names,
                    skipped_scope_def_names,
                    &mut haz_first_bytes,
                    &mut local_hazardous,
                    &mut new_macros,
                    &mut lex_hazard,
                ) {
                    return None;
                }
                at_sol = true;
            }
            b'%' if at_sol && lex_opts.digraphs && bytes.get(i + 1) == Some(&b':') => {
                let hash_loc = base.with_offset(lo + u32::try_from(i).ok()?);
                i += 2;
                prev_member_op = false;
                if !handle_fast_directive(
                    bytes,
                    &mut i,
                    hash_loc,
                    lex_opts.digraphs,
                    chain_ix,
                    arm_ix,
                    &mut next_dead,
                    &mut cur_branch,
                    &mut outer_branches,
                    &mut cond_stack,
                    &mut arm_results,
                    live_hazardous_names,
                    skipped_scope_def_names,
                    &mut haz_first_bytes,
                    &mut local_hazardous,
                    &mut new_macros,
                    &mut lex_hazard,
                ) {
                    return None;
                }
                at_sol = true;
            }
            b'{' => {
                at_sol = false;
                prev_member_op = false;
                let s = base.with_offset(lo + u32::try_from(i).ok()?);
                cur_branch.on_lbrace(Span::new(s, s.with_offset(1)));
                i += 1;
            }
            b'}' => {
                at_sol = false;
                prev_member_op = false;
                let s = base.with_offset(lo + u32::try_from(i).ok()?);
                cur_branch.on_rbrace(Span::new(s, s.with_offset(1)));
                i += 1;
            }
            b'<' if lex_opts.digraphs && bytes.get(i + 1) == Some(&b'%') => {
                at_sol = false;
                prev_member_op = false;
                let s = base.with_offset(lo + u32::try_from(i).ok()?);
                cur_branch.on_lbrace(Span::new(s, s.with_offset(2)));
                i += 2;
            }
            b'%' if lex_opts.digraphs && bytes.get(i + 1) == Some(&b'>') => {
                at_sol = false;
                prev_member_op = false;
                let s = base.with_offset(lo + u32::try_from(i).ok()?);
                cur_branch.on_rbrace(Span::new(s, s.with_offset(2)));
                i += 2;
            }
            b';' | b'=' | b'(' | b')' => {
                at_sol = false;
                prev_member_op = false;
                cur_branch.pending_scope_kw = None;
                i += 1;
            }
            b'.' if bytes.get(i + 1).is_some_and(u8::is_ascii_digit) => {
                at_sol = false;
                prev_member_op = false;
                i = skip_pp_number(bytes, i + 1);
            }
            b'.' => {
                at_sol = false;
                prev_member_op = true;
                i += 1;
            }
            b'-' if bytes.get(i + 1) == Some(&b'>') => {
                at_sol = false;
                prev_member_op = true;
                i += 2;
            }
            b':' if bytes.get(i + 1) == Some(&b':') => {
                at_sol = false;
                prev_member_op = true;
                i += 2;
            }
            b'"' | b'\'' => {
                at_sol = false;
                prev_member_op = false;
                if let Some(next_i) = skip_quoted(bytes, i + 1, b) {
                    i = next_i;
                } else {
                    lex_hazard = true;
                    break;
                }
            }
            b'0'..=b'9' => {
                at_sol = false;
                prev_member_op = false;
                i = skip_pp_number(bytes, i);
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                at_sol = false;
                let start = i;
                i += 1;
                while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                if i < len && (bytes[i] == b'\\' || bytes[i] >= 0x80) {
                    return None;
                }
                let ident = &bytes[start..i];
                // Prefixed raw string literal (`R"..."`, `LR"..."`, `uR"..."`, `UR"..."`, `u8R"..."`).
                if bytes.get(i) == Some(&b'"')
                    && matches!(ident, b"R" | b"LR" | b"uR" | b"UR" | b"u8R")
                {
                    prev_member_op = false;
                    if let Some(next_i) = skip_raw_string(bytes, i + 1) {
                        i = next_i;
                        continue;
                    }
                    lex_hazard = true;
                    break;
                }
                // Prefixed normal string or char literal (`L"..."`, `u'...'`, `u8"..."`, `U"..."`).
                if matches!(bytes.get(i), Some(b'"' | b'\''))
                    && matches!(ident, b"L" | b"u" | b"U" | b"u8")
                {
                    let q = bytes[i];
                    prev_member_op = false;
                    if let Some(next_i) = skip_quoted(bytes, i + 1, q) {
                        i = next_i;
                        continue;
                    }
                    lex_hazard = true;
                    break;
                }
                if !prev_member_op
                    && cur_branch.pending_scope_kw.is_none()
                    && matches!(ident, b"namespace" | b"extern" | b"export")
                {
                    let s = base.with_offset(lo + u32::try_from(start).ok()?);
                    let e = base.with_offset(lo + u32::try_from(i).ok()?);
                    cur_branch.pending_scope_kw = Some(Span::new(s, e));
                }
                prev_member_op = false;
                if !cur_branch.unknown && first_byte_marked(haz_first_bytes, ident[0]) {
                    let s = std::str::from_utf8(ident).ok()?;
                    if skipped_scope_def_names.contains_key(s)
                        || local_hazardous.iter().any(|n| n.as_ref() == s)
                    {
                        cur_branch.unknown = true;
                    } else if let Some(&fn_like) = live_hazardous_names.get(s)
                        && (!fn_like || next_non_ws_is_lparen_or_dir(bytes, i, lex_opts.digraphs))
                    {
                        cur_branch.unknown = true;
                    }
                }
            }
            0x80..=0xff => {
                return None;
            }
            _ => {
                at_sol = false;
                prev_member_op = false;
                i += 1;
            }
        }
    }

    let unclosed_nested = !cond_stack.is_empty();
    while let Some(mut nested) = cond_stack.pop() {
        cur_branch.unknown = true;
        let res = cur_branch.finalize();
        if let Some(ix) = nested.current_arm {
            arm_results.push((ix, res));
        }
        nested.arms.push(res);
        cur_branch = outer_branches.pop().unwrap_or_default();
        cur_branch.unknown = true;
    }

    if lex_hazard || unclosed_nested {
        cur_branch.unknown = true;
    }
    arm_results.push((arm_ix, cur_branch.finalize()));
    arm_results.sort_unstable_by_key(|&(ix, _)| ix);
    Some(ScanResult { arms: arm_results, new_macros })
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn handle_fast_directive(
    bytes: &[u8],
    i: &mut usize,
    hash_loc: Loc,
    digraphs: bool,
    chain_ix: CondIx,
    arm_ix: CondIx,
    next_dead: &mut impl FnMut(Loc) -> Option<CondIx>,
    cur_branch: &mut BranchState,
    outer_branches: &mut Vec<BranchState>,
    cond_stack: &mut Vec<NestedCond>,
    arm_results: &mut Vec<(CondIx, ScopeNeutrality)>,
    live_hazardous_names: &FxHashMap<Box<str>, bool>,
    skipped_scope_def_names: &FxHashMap<Box<str>, bool>,
    haz_first_bytes: &mut [u64; 2],
    local_hazardous: &mut Vec<Box<str>>,
    new_macros: &mut Vec<CondScopeMacro>,
    lex_hazard: &mut bool,
) -> bool {
    if !skip_dir_ws(bytes, i, lex_hazard) {
        return true;
    }
    let start = *i;
    if start >= bytes.len() || !(bytes[start].is_ascii_alphabetic() || bytes[start] == b'_') {
        skip_dir_to_eol_raw(bytes, i, lex_hazard);
        return true;
    }
    *i += 1;
    while *i < bytes.len() && (bytes[*i].is_ascii_alphanumeric() || bytes[*i] == b'_') {
        *i += 1;
    }
    if *i < bytes.len() && (bytes[*i] == b'\\' || bytes[*i] >= 0x80) {
        return false;
    }
    let dir = &bytes[start..*i];
    match dir {
        b"if" | b"ifdef" | b"ifndef" => {
            let mut line_haz = false;
            skip_dir_to_eol(bytes, i, &mut line_haz);
            if line_haz {
                cur_branch.unknown = true;
            }
            let dead_ix = next_dead(hash_loc);
            cond_stack.push(NestedCond { current_arm: dead_ix, has_else: false, arms: Vec::new() });
            outer_branches.push(std::mem::take(cur_branch));
        }
        b"elif" | b"elifdef" | b"elifndef" => {
            let mut line_haz = false;
            skip_dir_to_eol(bytes, i, &mut line_haz);
            let dead_ix = next_dead(hash_loc);
            if let Some(nested) = cond_stack.last_mut() {
                if line_haz {
                    cur_branch.unknown = true;
                }
                let finished = std::mem::take(cur_branch).finalize();
                if let Some(prev_ix) = nested.current_arm {
                    arm_results.push((prev_ix, finished));
                }
                nested.arms.push(finished);
                if nested.has_else {
                    nested.arms.push(ScopeNeutrality::Unknown);
                }
                nested.current_arm = dead_ix;
            } else {
                cur_branch.unknown = true;
            }
        }
        b"else" => {
            let mut line_haz = false;
            skip_dir_to_eol_raw(bytes, i, &mut line_haz);
            let dead_ix = next_dead(hash_loc);
            if let Some(nested) = cond_stack.last_mut() {
                if line_haz {
                    cur_branch.unknown = true;
                }
                let finished = std::mem::take(cur_branch).finalize();
                if let Some(prev_ix) = nested.current_arm {
                    arm_results.push((prev_ix, finished));
                }
                nested.arms.push(finished);
                if nested.has_else {
                    nested.arms.push(ScopeNeutrality::Unknown);
                }
                nested.has_else = true;
                nested.current_arm = dead_ix;
            } else {
                cur_branch.unknown = true;
            }
        }
        b"endif" => {
            let mut line_haz = false;
            skip_dir_to_eol_raw(bytes, i, &mut line_haz);
            let _ = next_dead(hash_loc);
            if let Some(mut nested) = cond_stack.pop() {
                if line_haz {
                    cur_branch.unknown = true;
                }
                let finished = cur_branch.finalize();
                if let Some(prev_ix) = nested.current_arm {
                    arm_results.push((prev_ix, finished));
                }
                nested.arms.push(finished);
                *cur_branch = outer_branches.pop().unwrap_or_default();
                fold_nested_cond(cur_branch, &nested);
            } else {
                cur_branch.unknown = true;
            }
        }
        b"include" | b"include_next" | b"import" => {
            skip_dir_to_eol_raw(bytes, i, lex_hazard);
            cur_branch.unknown = true;
        }
        b"define" => {
            if !fast_scan_skipped_define(
                bytes,
                i,
                digraphs,
                chain_ix,
                arm_ix,
                live_hazardous_names,
                skipped_scope_def_names,
                haz_first_bytes,
                local_hazardous,
                new_macros,
                lex_hazard,
            ) {
                return false;
            }
        }
        b"undef" => {
            if skip_dir_ws(bytes, i, lex_hazard)
                && *i < bytes.len()
                && (bytes[*i].is_ascii_alphabetic() || bytes[*i] == b'_')
            {
                let ns = *i;
                *i += 1;
                while *i < bytes.len() && (bytes[*i].is_ascii_alphanumeric() || bytes[*i] == b'_') {
                    *i += 1;
                }
                if *i < bytes.len() && (bytes[*i] == b'\\' || bytes[*i] >= 0x80) {
                    return false;
                }
                if let Ok(name) = std::str::from_utf8(&bytes[ns..*i]) {
                    new_macros.push(CondScopeMacro {
                        name: name.into(),
                        chain: chain_ix,
                        arm: arm_ix,
                        kind: CondScopeMacroKind::SkippedRedefOrUndef,
                        function_like: false,
                    });
                }
            }
            skip_dir_to_eol_raw(bytes, i, lex_hazard);
        }
        _ => {
            skip_dir_to_eol_raw(bytes, i, lex_hazard);
        }
    }
    true
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn fast_scan_skipped_define(
    bytes: &[u8],
    i: &mut usize,
    digraphs: bool,
    chain_ix: CondIx,
    arm_ix: CondIx,
    live_hazardous_names: &FxHashMap<Box<str>, bool>,
    skipped_scope_def_names: &FxHashMap<Box<str>, bool>,
    haz_first_bytes: &mut [u64; 2],
    local_hazardous: &mut Vec<Box<str>>,
    new_macros: &mut Vec<CondScopeMacro>,
    lex_hazard: &mut bool,
) -> bool {
    if !skip_dir_ws(bytes, i, lex_hazard) {
        return true;
    }
    if *i >= bytes.len() || !(bytes[*i].is_ascii_alphabetic() || bytes[*i] == b'_') {
        skip_dir_to_eol(bytes, i, lex_hazard);
        return true;
    }
    let ns = *i;
    *i += 1;
    while *i < bytes.len() && (bytes[*i].is_ascii_alphanumeric() || bytes[*i] == b'_') {
        *i += 1;
    }
    if *i < bytes.len() && (bytes[*i] == b'\\' || bytes[*i] >= 0x80) {
        return false;
    }
    let Ok(macro_name) = std::str::from_utf8(&bytes[ns..*i]) else {
        return false;
    };

    let mut params: Vec<&[u8]> = Vec::new();
    let mut function_like = false;
    if bytes.get(*i) == Some(&b'(') {
        function_like = true;
        *i += 1;
        loop {
            if !skip_dir_ws(bytes, i, lex_hazard) || *i >= bytes.len() {
                new_macros.push(CondScopeMacro {
                    name: macro_name.into(),
                    chain: chain_ix,
                    arm: arm_ix,
                    kind: CondScopeMacroKind::SkippedRedefOrUndef,
                    function_like: true,
                });
                return true;
            }
            match bytes[*i] {
                b')' => {
                    *i += 1;
                    break;
                }
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                    let ps = *i;
                    *i += 1;
                    while *i < bytes.len()
                        && (bytes[*i].is_ascii_alphanumeric() || bytes[*i] == b'_')
                    {
                        *i += 1;
                    }
                    if *i < bytes.len() && (bytes[*i] == b'\\' || bytes[*i] >= 0x80) {
                        return false;
                    }
                    params.push(&bytes[ps..*i]);
                }
                0x80..=0xff => return false,
                _ => *i += 1,
            }
        }
    }

    let mut brace_depth = 0i32;
    let mut min_depth = 0i32;
    let mut hazardous = false;
    let mut pending_scope_kw = false;
    let mut after_extern = false;
    let mut after_using = false;

    while *i < bytes.len() {
        match bytes[*i] {
            b' ' | b'\t' | 0x0b | 0x0c => *i += 1,
            b'\n' => {
                *i += 1;
                break;
            }
            b'\r' => {
                *i += if bytes.get(*i + 1) == Some(&b'\n') { 2 } else { 1 };
                break;
            }
            b'\\' => {
                if let Some(next_i) = skip_line_splice(bytes, *i) {
                    *i = next_i;
                } else {
                    return false;
                }
            }
            b'/' if bytes.get(*i + 1) == Some(&b'/') => {
                *i = skip_line_comment(bytes, *i + 2);
                break;
            }
            b'/' if bytes.get(*i + 1) == Some(&b'*') => {
                if let Some(next_i) = skip_block_comment(bytes, *i + 2) {
                    *i = next_i;
                } else {
                    *lex_hazard = true;
                    *i = bytes.len();
                    break;
                }
            }
            b'{' => {
                brace_depth = brace_depth.saturating_add(1);
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
                *i += 1;
            }
            b'}' => {
                brace_depth = brace_depth.saturating_sub(1);
                min_depth = min_depth.min(brace_depth);
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
                *i += 1;
            }
            b';' => {
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
                *i += 1;
            }
            b'<' if digraphs && bytes.get(*i + 1) == Some(&b'%') => {
                brace_depth = brace_depth.saturating_add(1);
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
                *i += 2;
            }
            b'%' if digraphs && bytes.get(*i + 1) == Some(&b'>') => {
                brace_depth = brace_depth.saturating_sub(1);
                min_depth = min_depth.min(brace_depth);
                pending_scope_kw = false;
                after_extern = false;
                after_using = false;
                *i += 2;
            }
            b'%' if digraphs && bytes.get(*i..*i + 4) == Some(b"%:%:") => {
                hazardous = true;
                after_extern = false;
                after_using = false;
                *i += 4;
            }
            b'#' if bytes.get(*i + 1) == Some(&b'#') => {
                hazardous = true;
                after_extern = false;
                after_using = false;
                *i += 2;
            }
            b'"' | b'\'' => {
                let q = bytes[*i];
                if q == b'"' && after_extern {
                    pending_scope_kw = true;
                }
                after_extern = false;
                after_using = false;
                if let Some(next_i) = skip_quoted(bytes, *i + 1, q) {
                    *i = next_i;
                } else {
                    *lex_hazard = true;
                    skip_dir_to_eol(bytes, i, lex_hazard);
                    break;
                }
            }
            b'0'..=b'9' => {
                after_extern = false;
                after_using = false;
                *i = skip_pp_number(bytes, *i);
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let ts = *i;
                *i += 1;
                while *i < bytes.len() && (bytes[*i].is_ascii_alphanumeric() || bytes[*i] == b'_') {
                    *i += 1;
                }
                if *i < bytes.len() && (bytes[*i] == b'\\' || bytes[*i] >= 0x80) {
                    return false;
                }
                let ident = &bytes[ts..*i];
                if bytes.get(*i) == Some(&b'"')
                    && matches!(ident, b"R" | b"LR" | b"uR" | b"UR" | b"u8R")
                {
                    if after_extern {
                        pending_scope_kw = true;
                    }
                    after_extern = false;
                    after_using = false;
                    if let Some(next_i) = skip_raw_string(bytes, *i + 1) {
                        *i = next_i;
                        continue;
                    }
                    *lex_hazard = true;
                    *i = bytes.len();
                    break;
                }
                if matches!(bytes.get(*i), Some(b'"' | b'\''))
                    && matches!(ident, b"L" | b"u" | b"U" | b"u8")
                {
                    let q = bytes[*i];
                    if q == b'"' && after_extern {
                        pending_scope_kw = true;
                    }
                    after_extern = false;
                    after_using = false;
                    if let Some(next_i) = skip_quoted(bytes, *i + 1, q) {
                        *i = next_i;
                        continue;
                    }
                    *lex_hazard = true;
                    skip_dir_to_eol(bytes, i, lex_hazard);
                    break;
                }
                if params.contains(&ident) {
                    after_extern = false;
                    after_using = false;
                } else {
                    if ident == b"namespace" && !after_using {
                        pending_scope_kw = true;
                    }
                    after_extern = ident == b"extern";
                    after_using = ident == b"using";
                    if !hazardous && first_byte_marked(*haz_first_bytes, ident[0]) {
                        let Ok(s) = std::str::from_utf8(ident) else { return false };
                        if skipped_scope_def_names.contains_key(s)
                            || live_hazardous_names.contains_key(s)
                            || local_hazardous.iter().any(|n| n.as_ref() == s)
                        {
                            hazardous = true;
                        }
                    }
                }
            }
            0x80..=0xff => return false,
            _ => {
                after_extern = false;
                after_using = false;
                *i += 1;
            }
        }
    }

    let is_haz = hazardous || pending_scope_kw || brace_depth != 0 || min_depth < 0;
    let boxed: Box<str> = macro_name.into();
    let kind = if is_haz {
        if !local_hazardous.iter().any(|n| n.as_ref() == boxed.as_ref()) {
            if let Some(&b0) = boxed.as_bytes().first() {
                mark_first_byte(haz_first_bytes, b0);
            }
            local_hazardous.push(boxed.clone());
        }
        CondScopeMacroKind::SkippedScopeDef
    } else {
        CondScopeMacroKind::SkippedRedefOrUndef
    };
    new_macros.push(CondScopeMacro {
        name: boxed,
        chain: chain_ix,
        arm: arm_ix,
        kind,
        function_like,
    });
    true
}

/// Skips `\` followed by optional horizontal whitespace and `\n` or `\r\n`.
#[inline]
fn skip_line_splice(bytes: &[u8], backslash: usize) -> Option<usize> {
    let mut j = backslash + 1;
    while j < bytes.len() && matches!(bytes[j], b' ' | b'\t' | 0x0b | 0x0c) {
        j += 1;
    }
    match bytes.get(j) {
        Some(b'\n') => Some(j + 1),
        Some(b'\r') => Some(if bytes.get(j + 1) == Some(&b'\n') { j + 2 } else { j + 1 }),
        _ => None,
    }
}

/// Skips from after `//` through the logical newline (respecting line splices).
fn skip_line_comment(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => {
                if let Some(next_i) = skip_line_splice(bytes, i) {
                    i = next_i;
                } else {
                    i += 1;
                }
            }
            b'\n' => return i + 1,
            b'\r' => return if bytes.get(i + 1) == Some(&b'\n') { i + 2 } else { i + 1 },
            _ => i += 1,
        }
    }
    i
}

/// Skips from after `/*` through `*/`. Returns `None` if unterminated.
fn skip_block_comment(bytes: &[u8], mut i: usize) -> Option<usize> {
    while i + 1 < bytes.len() {
        if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            return Some(i + 2);
        }
        i += 1;
    }
    None
}

/// Skips horizontal whitespace, block comments, and line splices inside a
/// directive line. Returns `false` if the logical line ended before a token.
fn skip_dir_ws(bytes: &[u8], i: &mut usize, lex_hazard: &mut bool) -> bool {
    while *i < bytes.len() {
        match bytes[*i] {
            b' ' | b'\t' | 0x0b | 0x0c => *i += 1,
            b'\\' => {
                if let Some(next_i) = skip_line_splice(bytes, *i) {
                    *i = next_i;
                } else {
                    return true;
                }
            }
            b'/' if bytes.get(*i + 1) == Some(&b'*') => {
                if let Some(next_i) = skip_block_comment(bytes, *i + 2) {
                    *i = next_i;
                } else {
                    *lex_hazard = true;
                    *i = bytes.len();
                    return false;
                }
            }
            b'/' if bytes.get(*i + 1) == Some(&b'/') => {
                *i = skip_line_comment(bytes, *i + 2);
                return false;
            }
            b'\n' => {
                *i += 1;
                return false;
            }
            b'\r' => {
                *i += if bytes.get(*i + 1) == Some(&b'\n') { 2 } else { 1 };
                return false;
            }
            _ => return true,
        }
    }
    false
}

/// Skips the rest of a directive's logical line without checking string/char
/// quotes (used for `#error`, `#warning`, `#include`, `#pragma`, etc.).
fn skip_dir_to_eol_raw(bytes: &[u8], i: &mut usize, lex_hazard: &mut bool) {
    while *i < bytes.len() {
        match bytes[*i] {
            b'\n' => {
                *i += 1;
                return;
            }
            b'\r' => {
                *i += if bytes.get(*i + 1) == Some(&b'\n') { 2 } else { 1 };
                return;
            }
            b'\\' => {
                if let Some(next_i) = skip_line_splice(bytes, *i) {
                    *i = next_i;
                } else {
                    *i += 1;
                }
            }
            b'/' if bytes.get(*i + 1) == Some(&b'/') => {
                *i = skip_line_comment(bytes, *i + 2);
                return;
            }
            b'/' if bytes.get(*i + 1) == Some(&b'*') => {
                if let Some(next_i) = skip_block_comment(bytes, *i + 2) {
                    *i = next_i;
                } else {
                    *lex_hazard = true;
                    *i = bytes.len();
                    return;
                }
            }
            _ => *i += 1,
        }
    }
}

/// Skips the rest of a `#if`/`#elif` directive's logical line (comments,
/// numbers with digit separators, strings, splices).
fn skip_dir_to_eol(bytes: &[u8], i: &mut usize, lex_hazard: &mut bool) {
    while *i < bytes.len() {
        match bytes[*i] {
            b'\n' => {
                *i += 1;
                return;
            }
            b'\r' => {
                *i += if bytes.get(*i + 1) == Some(&b'\n') { 2 } else { 1 };
                return;
            }
            b'\\' => {
                if let Some(next_i) = skip_line_splice(bytes, *i) {
                    *i = next_i;
                } else {
                    *i += 1;
                }
            }
            b'/' if bytes.get(*i + 1) == Some(&b'/') => {
                *i = skip_line_comment(bytes, *i + 2);
                return;
            }
            b'/' if bytes.get(*i + 1) == Some(&b'*') => {
                if let Some(next_i) = skip_block_comment(bytes, *i + 2) {
                    *i = next_i;
                } else {
                    *lex_hazard = true;
                    *i = bytes.len();
                    return;
                }
            }
            b'0'..=b'9' => {
                *i = skip_pp_number(bytes, *i);
            }
            b'"' | b'\'' => {
                let q = bytes[*i];
                if let Some(next_i) = skip_quoted(bytes, *i + 1, q) {
                    *i = next_i;
                } else {
                    *lex_hazard = true;
                    *i += 1;
                }
            }
            _ => *i += 1,
        }
    }
}

/// Skips from after opening `"` or `'` to after matching quote.
fn skip_quoted(bytes: &[u8], mut i: usize, quote: u8) -> Option<usize> {
    while i < bytes.len() {
        let b = bytes[i];
        if b == quote {
            return Some(i + 1);
        }
        if b == b'\\' {
            if let Some(next_i) = skip_line_splice(bytes, i) {
                i = next_i;
            } else if i + 1 < bytes.len() {
                i += 2;
            } else {
                return None;
            }
        } else if b == b'\n' || b == b'\r' {
            return None;
        } else {
            i += 1;
        }
    }
    None
}

/// Skips from after `"` of `R"delim(...)delim"`. Returns `None` on invalid
/// delimiter or unterminated literal.
fn skip_raw_string(bytes: &[u8], mut i: usize) -> Option<usize> {
    let delim_start = i;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'(' {
            let delim = &bytes[delim_start..i];
            if delim.len() > 16 {
                return None;
            }
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b')'
                    && bytes.get(i + 1..i + 1 + delim.len()) == Some(delim)
                    && bytes.get(i + 1 + delim.len()) == Some(&b'"')
                {
                    return Some(i + 2 + delim.len());
                }
                i += 1;
            }
            return None;
        }
        if matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c | b'\\' | b')')
            || i - delim_start >= 16
        {
            return None;
        }
        i += 1;
    }
    None
}

/// Skips a preprocessing number (`[lex.ppnumber]`, including C++14 `'` digit
/// separators and exponent signs).
fn skip_pp_number(bytes: &[u8], mut i: usize) -> usize {
    let len = bytes.len();
    while i < len {
        match bytes[i] {
            b'e' | b'E' | b'p' | b'P' if matches!(bytes.get(i + 1), Some(b'+' | b'-')) => {
                i += 2;
            }
            b'\'' if bytes.get(i + 1).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_') => {
                i += 2;
            }
            b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'_' | b'.' => {
                i += 1;
            }
            _ => break,
        }
    }
    i
}

/// Peeks past whitespace/comments/splices to test whether a function-like macro
/// name is immediately followed by `(` or a start-of-line `#` / `%:` directive.
fn next_non_ws_is_lparen_or_dir(bytes: &[u8], mut i: usize, digraphs: bool) -> bool {
    let mut at_sol = false;
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | 0x0b | 0x0c => i += 1,
            b'\n' => {
                at_sol = true;
                i += 1;
            }
            b'\r' => {
                at_sol = true;
                i += if bytes.get(i + 1) == Some(&b'\n') { 2 } else { 1 };
            }
            b'\\' => {
                if let Some(next_i) = skip_line_splice(bytes, i) {
                    i = next_i;
                } else {
                    return false;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i = skip_line_comment(bytes, i + 2);
                at_sol = true;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                if let Some(next_i) = skip_block_comment(bytes, i + 2) {
                    i = next_i;
                } else {
                    return false;
                }
            }
            b'(' => return true,
            b'#' if at_sol => return true,
            b'%' if at_sol && digraphs && bytes.get(i + 1) == Some(&b':') => return true,
            _ => return false,
        }
    }
    false
}
