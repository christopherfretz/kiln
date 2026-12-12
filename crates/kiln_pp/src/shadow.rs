//! Shadow preprocessing (spec/pp.md "Shadow preprocessing", WP-3906):
//! alongside the real macro state, what is known about the state of a
//! *variant* run in which the volatile files' directives do not take
//! effect, so that every read the preprocessing record logs can say
//! whether it may find something else there.
//!
//! Step 1 (WP-3906a): shadow bindings and stacks, control, the read bits.
//! Where the later steps are precise (havoc at a mention, the skipped
//! groups of a diverged conditional, inclusion reads), this step uses
//! the fail-closed stand-in "every binding becomes unknown"
//! ([`ShadowState::world_unknown`]).

use std::sync::Arc;

use kiln_lex::Symbol;
use kiln_source::FileId;
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Builtin;
use crate::macros::{MacroDef, SymMap};
use crate::options::{Shadow, ShadowFile};
use crate::preprocessor::Preprocessor;
use crate::record::{
    CondKind, DIV_DIRECT, DIV_INDIRECT, PpRecord, ROW_CDIV, ROW_INFL, RecordFlags,
};

/// Per-symbol flags (`ShadowState::flags`). Bit 4 is reserved for the
/// param roots (`HAVOCKED`).
/// The name's shadow binding is not known to equal its real binding.
pub(crate) const HOT: u8 = 1;
/// The name is, or was, a macro here.
pub(crate) const EVER_MACRO: u8 = 2;
/// The name has had a `push_macro` / `pop_macro`.
pub(crate) const EVENTED: u8 = 4;
/// The name's shadow stack is unknown.
pub(crate) const STACK_UNKNOWN: u8 = 8;

/// `FileFrame::sh` bits: the file is volatile; the instance was entered
/// under influenced control or by a diverging decision; a volatile file
/// is on its include chain (itself included); its line state diverged;
/// one of its conditionals has a diverging read.
pub(crate) const F_VOLATILE: u8 = 1;
pub(crate) const F_BASE_INFL: u8 = 2;
pub(crate) const F_CHAIN_VOL: u8 = 4;
pub(crate) const F_LINE_DIV: u8 = 8;
pub(crate) const F_ANY_DIV: u8 = 16;

/// A binding: a definition, or `None` (not a macro).
type Binding = Option<Arc<MacroDef>>;

fn same(a: Option<&Arc<MacroDef>>, b: Option<&Arc<MacroDef>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

fn same_stack(a: &[Binding], b: &[Binding]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x.as_ref(), y.as_ref()))
}

/// The known differences of one name (an entry exists only for one).
#[derive(Debug, Default)]
pub(crate) struct NameShadow {
    /// `Some(x)`: the shadow binding is `x`, not the real one (only with
    /// `HOT`). `None`: equal to the real binding without `HOT`, unknown
    /// with it.
    bind: Option<Binding>,
    /// `Some(v)`: the shadow stack is `v`, not the real one.
    stack: Option<Vec<Binding>>,
    /// The real binding was made by a volatile `#define` / `#undef`.
    direct: bool,
}

/// Where an event happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Site {
    /// In a volatile file: it does not happen in a variant.
    Volatile,
    /// In stable text under clean control: it happens in every variant
    /// that reaches this point, as here.
    Clean,
    /// In stable text under influenced control: it may not happen.
    Influenced,
}

/// The shadow binding of a name.
#[derive(Debug)]
enum ShBind {
    Same,
    Known(Binding),
    Unknown,
}

/// The shadow state of one preprocessor run.
#[allow(clippy::struct_excessive_bools, reason = "independent facts, not a mode")]
pub(crate) struct ShadowState {
    pub(crate) opt: Shadow,
    /// Per symbol (by index): `HOT`, `EVER_MACRO`, `EVENTED`,
    /// `STACK_UNKNOWN`. Symbols past the end: `HOT` iff `world`.
    flags: Vec<u8>,
    names: SymMap<NameShadow>,
    /// A world-unknown event happened.
    pub(crate) world: bool,
    /// Every shadow stack is unknown.
    stacks_unknown: bool,
    /// Names whose `HOT` was cleared since the last world-unknown.
    resynced: Vec<Symbol>,
    /// The counter `__COUNTER__` reads diverged.
    pub(crate) counter_div: bool,
    /// Files whose `#pragma once` / `#import` mark may differ.
    pub(crate) once_div: FxHashSet<FileId>,
    /// Files whose include-guard mark may differ, or whose entry may
    /// differ (an instance that ran under influenced control: a later
    /// `#import` reads whether the file was entered).
    pub(crate) guard_div: FxHashSet<FileId>,
    /// The classifier's answers, per file.
    volatile: FxHashMap<FileId, FileClass>,
    /// Counts mentions (brackets a builtin's operand).
    pub(crate) mention_seq: u32,
    /// A mention in the operand of the directive being handled.
    pub(crate) dir_taint: bool,
    /// The divergence of the last mention, at its name token.
    pending: Option<(Loc, u8)>,
    /// The file about to be entered is entered under influenced control
    /// or by a diverging decision (set by the inclusion, taken by the
    /// entry).
    pub(crate) enter_infl: bool,
}

/// The classifier's answers for one file: volatile is sticky (any
/// spelling answered `true` makes the file volatile from then on); `false`
/// answers are kept per spelling.
#[derive(Default)]
struct FileClass {
    vol: bool,
    /// An instance was entered while the file was stable.
    entered_stable: bool,
    /// The spellings answered `false`.
    stable: Vec<Box<str>>,
}

impl ShadowState {
    pub(crate) fn new(opt: Shadow) -> ShadowState {
        ShadowState {
            opt,
            flags: Vec::new(),
            names: SymMap::default(),
            world: false,
            stacks_unknown: false,
            resynced: Vec::new(),
            counter_div: false,
            once_div: FxHashSet::default(),
            guard_div: FxHashSet::default(),
            volatile: FxHashMap::default(),
            mention_seq: 0,
            dir_taint: false,
            pending: None,
            enter_infl: false,
        }
    }

    /// The flags of `s`.
    #[inline]
    fn flag(&self, s: Symbol) -> u8 {
        self.flags.get(s.index() as usize).copied().unwrap_or(if self.world { HOT } else { 0 })
    }

    /// The shadow binding of `s` is not known to be the real one.
    #[inline]
    pub(crate) fn hot(&self, s: Symbol) -> bool {
        self.flag(s) & HOT != 0
    }

    fn slot(&mut self, s: Symbol) -> &mut u8 {
        let i = s.index() as usize;
        if i >= self.flags.len() {
            let fill = if self.world { HOT } else { 0 };
            self.flags.resize(i + 1, fill);
        }
        &mut self.flags[i]
    }

    pub(crate) fn set(&mut self, s: Symbol, f: u8) {
        *self.slot(s) |= f;
    }

    fn clear_hot(&mut self, s: Symbol) {
        let f = self.slot(s);
        if *f & HOT != 0 {
            *f &= !HOT;
            if self.world {
                self.resynced.push(s);
            }
        }
    }

    /// The divergence of a read of `s` now.
    pub(crate) fn name_div(&self, s: Symbol) -> u8 {
        if !self.hot(s) {
            0
        } else if self.names.get(&s).is_some_and(|e| e.direct && e.bind.is_some()) {
            DIV_DIRECT
        } else {
            DIV_INDIRECT
        }
    }

    fn binding(&self, s: Symbol) -> ShBind {
        if !self.hot(s) {
            return ShBind::Same;
        }
        match self.names.get(&s).and_then(|e| e.bind.as_ref()) {
            Some(b) => ShBind::Known(b.clone()),
            None => ShBind::Unknown,
        }
    }

    /// The shadow stack of `s` (`None`: unknown), the real one `real`.
    fn stack(&self, s: Symbol, real: &[Binding]) -> Option<Vec<Binding>> {
        if self.stacks_unknown || self.flag(s) & STACK_UNKNOWN != 0 {
            return None;
        }
        match self.names.get(&s).and_then(|e| e.stack.as_ref()) {
            Some(v) => Some(v.clone()),
            None => Some(real.to_vec()),
        }
    }

    fn stack_is_same(&self, s: Symbol) -> bool {
        !self.stacks_unknown
            && self.flag(s) & STACK_UNKNOWN == 0
            && self.names.get(&s).is_none_or(|e| e.stack.is_none())
    }

    /// The shadow binding of `s` is the real one.
    fn sync(&mut self, s: Symbol) {
        if let Some(e) = self.names.get_mut(&s) {
            e.bind = None;
            e.direct = false;
        }
        self.clear_hot(s);
    }

    /// The shadow binding of `s` is unknown.
    fn unknown(&mut self, s: Symbol) {
        if let Some(e) = self.names.get_mut(&s) {
            e.bind = None;
            e.direct = false;
        }
        self.set(s, HOT);
    }

    /// Known binding `b` for `s` (`HOT`).
    fn known(&mut self, s: Symbol, b: Binding, direct: bool) {
        let e = self.names.entry(s).or_default();
        e.bind = Some(b);
        e.direct = direct;
        self.set(s, HOT);
    }

    /// Drops what equals the real state (binding `real`, stack
    /// `real_stack`): a known binding equal to the real one, a known stack
    /// equal to the real one, an empty entry.
    fn normalize(&mut self, s: Symbol, real: Option<&Arc<MacroDef>>, real_stack: &[Binding]) {
        let Some(e) = self.names.get_mut(&s) else { return };
        let mut cool = false;
        if let Some(b) = &e.bind
            && same(b.as_ref(), real)
        {
            e.bind = None;
            e.direct = false;
            cool = true;
        }
        if let Some(v) = &e.stack
            && same_stack(v, real_stack)
        {
            e.stack = None;
        }
        if e.bind.is_none() && e.stack.is_none() {
            self.names.remove(&s);
        }
        if cool {
            self.clear_hot(s);
        }
    }

    /// `#define s` / `#undef s` at `site` (spec/pp.md "Shadow
    /// preprocessing", rule 6.1): `old` the binding before, `new` after.
    pub(crate) fn define(
        &mut self,
        s: Symbol,
        site: Site,
        old: Binding,
        new: Option<&Arc<MacroDef>>,
        real_stack: &[Binding],
    ) {
        if new.is_some() {
            self.set(s, EVER_MACRO);
        }
        match site {
            Site::Volatile => {
                if !self.hot(s) {
                    self.known(s, old, true);
                } else if let Some(e) = self.names.get_mut(&s) {
                    e.direct = e.bind.is_some();
                }
            }
            Site::Clean => self.sync(s),
            Site::Influenced => self.unknown(s),
        }
        self.normalize(s, new, real_stack);
    }

    /// `push_macro("s")` at `site` (rule 6.2), before the real push of
    /// `real` onto `real_stack`.
    pub(crate) fn push(
        &mut self,
        s: Symbol,
        site: Site,
        real: Option<&Arc<MacroDef>>,
        real_stack: &[Binding],
    ) {
        self.set(s, EVENTED);
        match site {
            Site::Volatile => {
                if self.stack_is_same(s) {
                    self.names.entry(s).or_default().stack = Some(real_stack.to_vec());
                }
            }
            Site::Clean => match (self.stack(s, real_stack), self.binding(s)) {
                (None, _) | (_, ShBind::Unknown) => self.set(s, STACK_UNKNOWN),
                (Some(_), ShBind::Same) if self.stack_is_same(s) => {}
                (Some(mut v), b) => {
                    v.push(match b {
                        ShBind::Known(x) => x,
                        _ => real.cloned(),
                    });
                    self.names.entry(s).or_default().stack = Some(v);
                }
            },
            Site::Influenced => self.set(s, STACK_UNKNOWN),
        }
        let mut after = real_stack.to_vec();
        after.push(real.cloned());
        self.normalize(s, real, &after);
    }

    /// `pop_macro("s")` at `site` (rule 6.3), before the real pop:
    /// `real` the binding, `real_stack` the stack (empty: an unmatched
    /// pop, which changes nothing here).
    pub(crate) fn pop(
        &mut self,
        s: Symbol,
        site: Site,
        real: Option<&Arc<MacroDef>>,
        real_stack: &[Binding],
    ) {
        self.set(s, EVENTED);
        let (new_real, after) = match real_stack.split_last() {
            Some((top, rest)) => (top.clone(), rest),
            None => (real.cloned(), real_stack),
        };
        match site {
            Site::Volatile => {
                if self.stack_is_same(s) {
                    self.names.entry(s).or_default().stack = Some(real_stack.to_vec());
                }
                if !self.hot(s) {
                    self.known(s, real.cloned(), false);
                } else if let Some(e) = self.names.get_mut(&s) {
                    e.direct = false;
                }
            }
            Site::Clean => match self.stack(s, real_stack) {
                None => self.unknown(s),
                Some(mut v) => {
                    let explicit = !self.stack_is_same(s);
                    let b = match v.pop() {
                        Some(x) => ShBind::Known(x),
                        None => match self.binding(s) {
                            ShBind::Same => ShBind::Known(real.cloned()),
                            b => b,
                        },
                    };
                    if explicit {
                        self.names.entry(s).or_default().stack = Some(v);
                    }
                    match b {
                        ShBind::Same | ShBind::Unknown => self.unknown(s),
                        ShBind::Known(x) if same(x.as_ref(), new_real.as_ref()) => self.sync(s),
                        ShBind::Known(x) => self.known(s, x, false),
                    }
                }
            },
            Site::Influenced => {
                self.set(s, STACK_UNKNOWN);
                self.unknown(s);
            }
        }
        self.normalize(s, new_real.as_ref(), after);
    }

    /// Every shadow binding and stack becomes unknown, and the counter
    /// diverges (a file not read here may be included in a variant).
    /// After the first, a call costs the names re-bound since the last.
    pub(crate) fn world_unknown(&mut self, nsyms: usize) {
        if self.world {
            for s in std::mem::take(&mut self.resynced) {
                self.set(s, HOT);
            }
        } else {
            self.world = true;
            if self.flags.len() < nsyms {
                self.flags.resize(nsyms, HOT);
            }
            for f in &mut self.flags {
                *f |= HOT;
            }
        }
        if !self.names.is_empty() {
            self.names.clear();
        }
        self.stacks_unknown = true;
        self.counter_div = true;
    }

    /// Whether `file`, reached by the spelling `name`, is volatile (the
    /// classifier, asked once per file and spelling; sticky once `true`),
    /// and whether this answer turned a file already entered as stable
    /// volatile.
    fn classify(&mut self, file: FileId, name: &str, system: bool) -> (bool, bool) {
        let f = &self.opt.volatile.0;
        let c = self.volatile.entry(file).or_default();
        if c.vol {
            return (true, false);
        }
        if c.stable.iter().any(|s| **s == *name) {
            return (false, false);
        }
        if f(&ShadowFile { file, name, system }) {
            c.vol = true;
            (true, c.entered_stable)
        } else {
            c.stable.push(name.into());
            (false, false)
        }
    }

    /// The pending mention's divergence if it is at `at`.
    fn take_pending(&mut self, at: Loc) -> u8 {
        match self.pending {
            Some((l, d)) if l == at => {
                self.pending = None;
                d
            }
            _ => 0,
        }
    }

    /// The number of names with a known difference.
    #[cfg(test)]
    fn known_names(&self) -> usize {
        self.names.len()
    }
}

/// Shadow preprocessing reads the full record: with it on, `opts`
/// records in `Full` scope.
pub(crate) fn force_record(opts: &mut crate::PpOptions) {
    if opts.shadow.is_some() {
        opts.pp_record = true;
        opts.pp_record_scope = crate::PpRecordScope::Full;
    }
}

impl Preprocessor<'_, '_> {
    /// Turns shadow preprocessing on (from `Preprocessor::new`).
    pub(crate) fn shadow_start(&mut self) {
        let Some(opt) = self.opts.shadow.clone() else { return };
        let mut sh = ShadowState::new(opt);
        for &s in self.macros.map.keys() {
            sh.set(s, EVER_MACRO);
        }
        if let Some(r) = self.record.as_deref_mut() {
            r.enable_shadow(sh.opt.havoc, sh.opt.params);
            if self.opts.asm {
                // The assembler pass-through is not followed.
                r.set_flag(RecordFlags::SHADOW_INCOMPLETE);
            }
        }
        self.shadow = Some(Box::new(sh));
    }

    /// The `FileFrame::sh` bits of `file`, being entered: asks the
    /// classifier, and takes the chain from the includer and whether the
    /// inclusion entering it was influenced (`ShadowState::enter_infl`).
    pub(crate) fn shadow_enter(&mut self, file: FileId, system: bool) -> u8 {
        if self.shadow.is_none() {
            return 0;
        }
        let parent = self.cur_file_ref().map_or(0, |f| f.sh);
        let builtin = self.sm.is_virtual(file) && self.sm.file_name(file) == "<built-in>";
        let name = self.sm.file_name(file);
        let Some(sh) = self.shadow.as_deref_mut() else { return 0 };
        let (vol, turned) = if builtin { (false, false) } else { sh.classify(file, name, system) };
        if !vol && !builtin {
            sh.volatile.entry(file).or_default().entered_stable = true;
        }
        let infl = std::mem::take(&mut sh.enter_infl);
        if turned {
            self.shadow_incomplete();
        }
        let mut bits = parent & F_CHAIN_VOL;
        if vol {
            bits |= F_VOLATILE | F_CHAIN_VOL;
        }
        if infl && parent & F_VOLATILE == 0 {
            bits |= F_BASE_INFL;
        }
        bits
    }

    /// The innermost file frame's `sh` bits.
    fn sh_frame(&self) -> u8 {
        self.cur_file_ref().map_or(0, |f| f.sh)
    }

    /// Control at this point of a stable instance is influenced (spec/pp.md
    /// "Shadow preprocessing", Control).
    pub(crate) fn shadow_ctl(&self) -> bool {
        let Some(sh) = self.shadow.as_deref() else { return false };
        if sh.dir_taint {
            return true;
        }
        let Some(f) = self.cur_file_ref() else { return false };
        match f.conds.last() {
            Some(c) => {
                self.record.as_deref().and_then(|r| r.shadow_row(c.rec)).is_none_or(|b| b != 0)
            }
            None => f.sh & F_BASE_INFL != 0,
        }
    }

    /// Where an event at this point happens.
    pub(crate) fn shadow_site(&self) -> Site {
        if self.sh_frame() & F_VOLATILE != 0 {
            Site::Volatile
        } else if self.shadow_ctl() {
            Site::Influenced
        } else {
            Site::Clean
        }
    }

    /// Every binding becomes unknown (the step-1 stand-in for what a
    /// variant may run that this run does not read).
    pub(crate) fn shadow_world(&mut self) {
        let n = self.interner.len();
        if let Some(sh) = self.shadow.as_deref_mut() {
            sh.world_unknown(n);
            if let Some(s) = self.record.as_deref_mut().and_then(|r| r.shadow_mut()) {
                s.info.stats.world_unknowns += 1;
            }
        }
    }

    /// Shadow preprocessing cannot follow what just happened (a restored
    /// prefix, a header unit's macros): `SHADOW_INCOMPLETE` and
    /// world-unknown.
    pub(crate) fn shadow_incomplete(&mut self) {
        if self.shadow.is_none() {
            return;
        }
        if let Some(r) = self.record.as_deref_mut() {
            r.set_flag(RecordFlags::SHADOW_INCOMPLETE);
        }
        self.shadow_world();
    }

    /// The lookup, with expansion on, of `s` (its token at `at`): a
    /// mention when `s` is hot and the innermost file is stable. Step 1:
    /// a mention makes every binding unknown.
    #[inline]
    pub(crate) fn shadow_mention(&mut self, s: Symbol, at: Loc) {
        if let Some(sh) = self.shadow.as_deref()
            && sh.hot(s)
        {
            self.shadow_mention_slow(s, at);
        }
    }

    #[cold]
    fn shadow_mention_slow(&mut self, s: Symbol, at: Loc) {
        if self.sh_frame() & F_VOLATILE != 0 {
            return;
        }
        let in_directive = self.in_directive;
        let Some(sh) = self.shadow.as_deref_mut() else { return };
        sh.pending = Some((at, sh.name_div(s)));
        sh.mention_seq = sh.mention_seq.wrapping_add(1);
        if in_directive {
            sh.dir_taint = true;
        }
        if let Some(st) = self.record.as_deref_mut().and_then(|r| r.shadow_mut()) {
            st.info.stats.mentions += 1;
        }
        self.shadow_world();
    }

    /// The divergence of the read of an expansion of `def` (name token at
    /// `at`), entered while a directive is read: kept for the read the
    /// record logs for expansion `e`.
    pub(crate) fn shadow_expansion(&mut self, name: Symbol, at: Loc, e: u32, extra: u8) {
        if !self.in_directive || e == u32::MAX {
            return;
        }
        let Some(sh) = self.shadow.as_deref_mut() else { return };
        let d = sh.take_pending(at).max(sh.name_div(name)).max(extra);
        if d != 0
            && let Some(st) = self.record.as_deref_mut().and_then(|r| r.shadow_mut())
        {
            st.exp_div.push((e, d));
        }
    }

    /// The divergence the next `Tested` (`left == false`) or `Left` read
    /// of `s` at `at` takes.
    pub(crate) fn shadow_read(&mut self, s: Symbol, at: Loc, left: bool) {
        let Some(sh) = self.shadow.as_deref_mut() else { return };
        let mut d = sh.name_div(s);
        if left {
            d = d.max(sh.take_pending(at));
        }
        if let Some(st) = self.record.as_deref_mut().and_then(|r| r.shadow_mut()) {
            st.next = d;
        }
    }

    /// The divergence of builtin `b`'s value (spec/pp.md "Shadow
    /// preprocessing", builtins whose value is state); `seq0` the
    /// mention count before its operand was read.
    pub(crate) fn shadow_builtin(&self, b: Builtin, seq0: u32) -> u8 {
        let Some(sh) = self.shadow.as_deref() else { return 0 };
        let f = self.sh_frame();
        let main_vol = self.main_file.is_some_and(|m| sh.volatile.get(&m).is_some_and(|c| c.vol));
        let div = match b {
            Builtin::Counter => sh.counter_div,
            Builtin::Line => f & F_LINE_DIV != 0,
            Builtin::File | Builtin::FileName => f & (F_LINE_DIV | F_CHAIN_VOL) != 0,
            Builtin::IncludeLevel => f & F_CHAIN_VOL != 0,
            Builtin::BaseFile => main_vol,
            Builtin::Date | Builtin::Time | Builtin::Timestamp => false,
            Builtin::HasInclude
            | Builtin::HasIncludeNext
            | Builtin::HasEmbed
            | Builtin::Pragma
            | Builtin::HasFeature
            | Builtin::HasExtension
            | Builtin::HasBuiltin
            | Builtin::HasConstexprBuiltin
            | Builtin::HasAttribute
            | Builtin::HasCppAttribute
            | Builtin::HasCAttribute
            | Builtin::HasDeclspecAttribute
            | Builtin::HasWarning
            | Builtin::IsIdentifier
            | Builtin::IsTargetArch
            | Builtin::IsTargetVendor
            | Builtin::IsTargetOs
            | Builtin::IsTargetEnvironment
            | Builtin::IsTargetVariantOs
            | Builtin::IsTargetVariantEnvironment
            | Builtin::BuildingModule
            | Builtin::FltEvalMethod => sh.mention_seq != seq0,
        };
        if div { DIV_INDIRECT } else { 0 }
    }

    /// A `__COUNTER__` expansion: the counter diverges if it happens in a
    /// volatile file or under influenced control.
    pub(crate) fn shadow_counter(&mut self) {
        if self.shadow.is_some()
            && self.shadow_site() != Site::Clean
            && let Some(sh) = self.shadow.as_deref_mut()
        {
            sh.counter_div = true;
        }
    }

    /// `#define` / `#undef` of `s` (rule 6.1): `old` the binding before;
    /// the table holds the new one.
    pub(crate) fn shadow_define(&mut self, s: Symbol, old: Option<Arc<MacroDef>>) {
        if self.shadow.is_none() {
            return;
        }
        let site = self.shadow_site();
        let real_stack = self.pushed.get(&s).map_or(&[][..], Vec::as_slice);
        if let Some(sh) = self.shadow.as_deref_mut() {
            sh.define(s, site, old, self.macros.get_rc(s), real_stack);
        }
    }

    /// `push_macro("s")` (`push`) or `pop_macro("s")`, before the real
    /// stack and binding change (rules 6.2, 6.3).
    pub(crate) fn shadow_stack_event(&mut self, s: Symbol, push: bool) {
        if self.shadow.is_none() {
            return;
        }
        let site = self.shadow_site();
        let real_stack = self.pushed.get(&s).map_or(&[][..], Vec::as_slice);
        let real = self.macros.get_rc(s);
        if let Some(sh) = self.shadow.as_deref_mut() {
            if push {
                sh.push(s, site, real, real_stack);
            } else {
                sh.pop(s, site, real, real_stack);
            }
        }
    }

    /// `#pragma once` in the current file, or `#import` marking `file`:
    /// the mark may differ unless it happens in stable text under clean
    /// control.
    pub(crate) fn shadow_once(&mut self, file: FileId) {
        if self.shadow.is_some()
            && self.shadow_site() != Site::Clean
            && let Some(sh) = self.shadow.as_deref_mut()
        {
            sh.once_div.insert(file);
        }
    }

    /// `#line` or a line marker in the current instance.
    pub(crate) fn shadow_line(&mut self) {
        if self.shadow.is_some()
            && self.shadow_site() == Site::Influenced
            && let Some(f) = self.cur_file()
        {
            f.sh |= F_LINE_DIV;
        }
    }

    /// The conditional row `c` (`prev`: its conditional's previous row)
    /// was just pushed: its control and divergence.
    pub(crate) fn shadow_cond_row(&mut self, c: u32, kind: CondKind, prev: u32) {
        if self.shadow.is_none() {
            return;
        }
        let row_div = self.record.as_deref_mut().is_some_and(PpRecord::take_row_div)
            || self.shadow.as_deref().is_some_and(|s| s.dir_taint);
        let f = self.sh_frame();
        let rows = |r: u32| self.record.as_deref().and_then(|x| x.shadow_row(r));
        let bits = if f & F_VOLATILE != 0 {
            ROW_INFL
        } else if kind.is_opener() {
            // The enclosing control: the innermost open conditional (not
            // yet this one), else the instance's.
            let infl = match self.cur_file_ref().and_then(|x| x.conds.last()) {
                Some(o) => rows(o.rec).is_none_or(|b| b != 0),
                None => f & F_BASE_INFL != 0,
            };
            (u8::from(infl) * ROW_INFL) | (u8::from(row_div) * ROW_CDIV)
        } else {
            let p = if prev == u32::MAX { None } else { rows(prev) };
            match p {
                Some(p) => {
                    let infl = p != 0;
                    (u8::from(infl) * ROW_INFL) | (p & ROW_CDIV) | (u8::from(row_div) * ROW_CDIV)
                }
                None => ROW_INFL | (u8::from(row_div) * ROW_CDIV),
            }
        };
        if bits & ROW_CDIV != 0
            && f & F_VOLATILE == 0
            && let Some(fr) = self.cur_file()
        {
            fr.sh |= F_ANY_DIV;
        }
        if let Some(r) = self.record.as_deref_mut() {
            r.set_shadow_row(c, bits);
        }
    }

    /// A group of the innermost conditional is skipped (or its `#elif` is
    /// not evaluated): if the conditional has a diverging read, the group
    /// may run in a variant. Step 1: every binding becomes unknown and
    /// the instance's line state diverges.
    pub(crate) fn shadow_skip(&mut self) {
        if self.shadow.is_none() {
            return;
        }
        let Some(f) = self.cur_file_ref() else { return };
        if f.sh & F_VOLATILE != 0 {
            return;
        }
        let cdiv = match f.conds.last() {
            Some(c) => self
                .record
                .as_deref()
                .and_then(|r| r.shadow_row(c.rec))
                .is_none_or(|b| b & ROW_CDIV != 0),
            None => false,
        };
        if !cdiv {
            return;
        }
        if let Some(f) = self.cur_file() {
            f.sh |= F_LINE_DIV;
        }
        if let Some(st) = self.record.as_deref_mut().and_then(|r| r.shadow_mut()) {
            st.info.stats.diverged_skips += 1;
        }
        self.shadow_world();
    }

    /// An inclusion found `r.file`, now decided: `skipped` by its once
    /// mark, by an earlier entry (an `#import`, `import`; such an entry
    /// under influenced control is in `guard_div`) or by its guard. An
    /// `#import` marks the file (the mark may differ unless the site is
    /// clean). From a stable instance: a diverging skip makes every
    /// binding unknown, and an entry by a diverging decision or under
    /// influenced control has influenced control
    /// (`ShadowState::enter_infl`; left set if the entry then fails,
    /// which only adds influence). `r` is the lookup's result (`r.file`
    /// the file, found by `r.path`), `system` whether it is a system
    /// header.
    pub(crate) fn shadow_include(
        &mut self,
        r: &crate::ResolvedInclude,
        skipped: bool,
        import: bool,
        system: bool,
    ) {
        let file = r.file;
        let spelling = r.path.as_deref().unwrap_or_else(|| self.sm.file_name(file));
        let Some(sh) = self.shadow.as_deref_mut() else { return };
        // Classified by this lookup's spelling (spec/pp.md "Shadow
        // preprocessing", Options): a file met first by a stable spelling
        // and entered then turns volatile here, and that earlier instance
        // could not be followed.
        if sh.classify(file, spelling, system).1 {
            self.shadow_incomplete();
        }
        if self.sh_frame() & F_VOLATILE == 0 {
            self.shadow_decision(file, skipped);
        }
        if import {
            self.shadow_once(file);
        }
    }

    /// [`Self::shadow_include`] from a stable instance.
    fn shadow_decision(&mut self, file: FileId, skipped: bool) {
        let guard = self.guards.get(&file).copied();
        let Some(sh) = self.shadow.as_deref() else { return };
        let decision = sh.dir_taint
            || sh.world
            || sh.once_div.contains(&file)
            || sh.guard_div.contains(&file)
            || guard.is_some_and(|g| sh.hot(g));
        let ctl = self.shadow_ctl();
        if skipped {
            if decision {
                self.shadow_world();
            }
        } else if (decision || ctl)
            && let Some(sh) = self.shadow.as_deref_mut()
        {
            sh.enter_infl = true;
        }
    }

    /// The instance of `file` (`bits` its `FileFrame::sh`) ends, having
    /// `registered` an include guard or not: the mark (and, for a later
    /// `#import`, the entry) may differ unless
    /// the instance ran under clean control with no diverging
    /// conditional.
    pub(crate) fn shadow_guard(&mut self, file: FileId, bits: u8, registered: bool) {
        let Some(sh) = self.shadow.as_deref_mut() else { return };
        if bits & (F_VOLATILE | F_BASE_INFL | F_ANY_DIV) != 0 {
            sh.guard_div.insert(file);
        } else if registered {
            sh.guard_div.remove(&file);
        }
    }

    /// An inclusion reached the include depth limit: the decision depends
    /// on the whole chain.
    pub(crate) fn shadow_depth_limit(&mut self) {
        if self.shadow.is_some()
            && let Some(r) = self.record.as_deref_mut()
        {
            r.set_flag(RecordFlags::SHADOW_INCOMPLETE);
        }
    }

    /// A directive starts: no mention in its operand yet.
    pub(crate) fn shadow_directive(&mut self) {
        if let Some(sh) = self.shadow.as_deref_mut() {
            sh.dir_taint = false;
            sh.pending = None;
            if let Some(st) = self.record.as_deref_mut().and_then(|r| r.shadow_mut()) {
                st.exp_div.clear();
            }
        }
    }

    /// The current mention count (brackets a builtin's operand).
    pub(crate) fn shadow_seq(&self) -> u32 {
        self.shadow.as_deref().map_or(0, |s| s.mention_seq)
    }

    /// A directive in a stable file is dropped (inside macro arguments):
    /// a variant may run it.
    pub(crate) fn shadow_dropped_directive(&mut self) {
        if self.shadow.is_some() && self.sh_frame() & F_VOLATILE == 0 {
            self.shadow_world();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::macros::Flag;
    use crate::options::{Havoc, VolatileFn};
    use std::sync::Arc;

    fn def(n: Symbol) -> Arc<MacroDef> {
        Arc::new(MacroDef {
            name: n,
            name_span: kiln_source::Span::INVALID,
            params: Box::new([]),
            function_like: false,
            variadic: false,
            named_variadic: false,
            body: Box::new([]),
            rel: Box::new([]),
            def_start: Loc::INVALID,
            def_len: 0,
            builtin: None,
            enabled: Flag::new(true),
            used: Flag::new(false),
            allow_redef: Flag::new(false),
        })
    }

    fn state() -> ShadowState {
        let opt =
            Shadow { volatile: VolatileFn(Arc::new(|_| false)), havoc: Havoc::F1, params: false };
        ShadowState::new(opt)
    }

    const N: Symbol = Symbol::from_index(3);

    /// 6.1, volatile row: the shadow keeps the old binding, `Direct`; a
    /// volatile `#undef` back to it normalizes to equal.
    #[test]
    fn define_volatile() {
        let mut s = state();
        let d0 = def(N);
        let d1 = def(N);
        s.define(N, Site::Volatile, Some(d0.clone()), Some(&d1), &[]);
        assert_eq!(s.name_div(N), DIV_DIRECT);
        // A second volatile change keeps the known shadow binding.
        s.define(N, Site::Volatile, Some(d1.clone()), None, &[]);
        assert_eq!(s.name_div(N), DIV_DIRECT);
        // Back to the shadow's binding: equal again.
        s.define(N, Site::Volatile, None, Some(&d0), &[]);
        assert_eq!(s.name_div(N), 0);
        assert_eq!(s.known_names(), 0);
        // A volatile define of a name never defined: shadow undefined.
        s.define(N, Site::Volatile, Some(d0), Some(&d1), &[]);
        s.define(N, Site::Volatile, Some(d1), None, &[]);
        assert_eq!(s.name_div(N), DIV_DIRECT);
    }

    /// 6.1, stable rows: clean syncs, influenced makes unknown.
    #[test]
    fn define_stable() {
        let mut s = state();
        let d0 = def(N);
        let d1 = def(N);
        s.define(N, Site::Volatile, None, Some(&d0), &[]);
        s.define(N, Site::Influenced, Some(d0.clone()), Some(&d1), &[]);
        assert_eq!(s.name_div(N), DIV_INDIRECT);
        s.define(N, Site::Clean, Some(d1), Some(&d0), &[]);
        assert_eq!(s.name_div(N), 0);
        assert_eq!(s.known_names(), 0);
        s.define(N, Site::Influenced, Some(d0), None, &[]);
        assert_eq!(s.name_div(N), DIV_INDIRECT);
    }

    /// 6.2 and 6.3, r6: a volatile push / redefine / pop leaves nothing.
    #[test]
    fn balanced_volatile_stack() {
        let mut s = state();
        let d0 = def(N);
        let d9 = def(N);
        s.push(N, Site::Volatile, Some(&d0), &[]);
        s.define(N, Site::Volatile, Some(d0.clone()), None, &[Some(d0.clone())]);
        s.define(N, Site::Volatile, None, Some(&d9), &[Some(d0.clone())]);
        assert_eq!(s.name_div(N), DIV_DIRECT);
        s.pop(N, Site::Volatile, Some(&d9), &[Some(d0.clone())]);
        // Real: d0 again, stack empty; shadow: d0, stack empty.
        s.normalize(N, Some(&d0), &[]);
        assert_eq!(s.name_div(N), 0);
        assert_eq!(s.known_names(), 0);
    }

    /// 6.3 clean row: each pops its own stack (i06's shape).
    #[test]
    fn clean_pop_own_stack() {
        let mut s = state();
        let d0 = def(N);
        let c = def(N);
        // Real stack [d0, c], binding c; a volatile push of c.
        let st = vec![Some(d0.clone()), Some(c.clone())];
        s.push(N, Site::Volatile, Some(&c), &st);
        let st3 = vec![Some(d0.clone()), Some(c.clone()), Some(c.clone())];
        // First clean pop: real -> c, shadow pops its [d0, c] -> c: equal.
        s.pop(N, Site::Clean, Some(&c), &st3);
        assert_eq!(s.name_div(N), 0);
        // Second: real -> c, shadow -> d0: known, not direct.
        s.pop(N, Site::Clean, Some(&c), &st);
        assert_eq!(s.name_div(N), DIV_INDIRECT);
        assert!(matches!(s.binding(N), ShBind::Known(Some(ref x)) if Arc::ptr_eq(x, &d0)));
    }

    /// 6.2 clean push of an unknown binding, 6.3 pop of an unknown stack.
    #[test]
    fn unknown_stack() {
        let mut s = state();
        let d0 = def(N);
        s.define(N, Site::Influenced, None, Some(&d0), &[]);
        s.push(N, Site::Clean, Some(&d0), &[]);
        s.define(N, Site::Clean, Some(d0.clone()), None, &[Some(d0.clone())]);
        assert_eq!(s.name_div(N), 0);
        s.pop(N, Site::Clean, None, &[Some(d0)]);
        assert_eq!(s.name_div(N), DIV_INDIRECT);
    }

    /// 6.2 / 6.3 influenced rows.
    #[test]
    fn influenced_stack_events() {
        let mut s = state();
        let d0 = def(N);
        s.push(N, Site::Influenced, Some(&d0), &[]);
        assert_eq!(s.name_div(N), 0);
        s.pop(N, Site::Clean, Some(&d0), &[Some(d0.clone())]);
        assert_eq!(s.name_div(N), DIV_INDIRECT);
        s.define(N, Site::Clean, None, Some(&d0), &[]);
        s.pop(N, Site::Influenced, Some(&d0), &[]);
        assert_eq!(s.name_div(N), DIV_INDIRECT);
    }

    /// World-unknown: every name hot, later symbols too; a clean define
    /// is known again until the next world-unknown.
    #[test]
    fn world() {
        let mut s = state();
        let d0 = def(N);
        s.world_unknown(2);
        assert!(s.hot(N) && s.hot(Symbol::from_index(100)));
        s.define(N, Site::Clean, None, Some(&d0), &[]);
        assert!(!s.hot(N));
        s.world_unknown(2);
        assert!(s.hot(N));
        assert!(s.counter_div);
    }
}
