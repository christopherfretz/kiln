//! `#pragma pack`, `#pragma options align` and `#pragma align`
//! ([cpp.pragma]/1; clang `Sema::ActOnPragmaPack`,
//! `Sema::ActOnPragmaOptionsAlign` and `AlignPackStack`;
//! spec/sema-class.md §6.1).
//!
//! The three pragmas share one stack. The value in effect where a class
//! definition begins caps its members' alignment (`record_pack`, applied
//! by `act_on_start_record_definition`). The forms clang ignores are
//! ignored with clang's warnings; `pack(show)` prints the value. kiln's
//! targets are Linux and Windows, where `mac68k` alignment is clang's
//! error ("not supported on this target", `hasAlignMac68kSupport` is
//! Darwin-only), and `power` is `native` (only AIX differs).

use kiln_diag::DiagId;
use kiln_source::Loc;

use crate::Sema;

/// What a `#pragma pack(...)` does (clang `PragmaMsStackAction`): no flag
/// is `pack()`, a reset to the default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[allow(clippy::struct_excessive_bools, reason = "clang's four independent action bits")]
pub struct PackAction {
    /// `PSK_Set`: an alignment is given.
    pub set: bool,
    /// `PSK_Push`.
    pub push: bool,
    /// `PSK_Pop`.
    pub pop: bool,
    /// `PSK_Show`.
    pub show: bool,
}

/// The alignment of a `#pragma pack`, as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackAlignArg {
    /// An integer literal's value (`None`: too large for 64 bits).
    Int(Option<u64>),
    /// A numeric literal that is not an integer (`pack(1.0)`).
    NotInteger,
}

/// The argument of `#pragma options align=k` / `#pragma align=k` (clang
/// `PragmaOptionsAlignKind`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OptionsAlign {
    /// `native`.
    Native,
    /// `natural`.
    Natural,
    /// `packed`.
    Packed,
    /// `power` (AIX's; `native` elsewhere).
    Power,
    /// `mac68k` (Darwin only).
    Mac68k,
    /// `reset`.
    Reset,
}

/// The alignment mode of a stack value (clang `AlignPackInfo::Mode`;
/// `Mac68k` never gets in, see the module docs).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
pub(crate) enum AlignMode {
    #[default]
    Native,
    Natural,
    Packed,
}

/// One value of the stack (clang `AlignPackInfo` on kiln's targets).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
pub(crate) struct PackValue {
    mode: AlignMode,
    /// Set by `#pragma pack` (clang `IsPackAttr`).
    pack_attr: bool,
    /// The pack value in bytes (0: none).
    n: u16,
}

impl PackValue {
    /// The value whose [`PackValue::max_field_align`] is `n` (a class
    /// template pattern's, for its instantiations).
    pub(crate) fn with_max_field_align(n: u16) -> Self {
        PackValue { mode: AlignMode::Native, pack_attr: n != 0, n }
    }

    /// The maximum member alignment it imposes in bytes (0: none; clang
    /// `AddAlignmentAttributesForRecord`'s `MaxFieldAlignmentAttr`).
    pub(crate) fn max_field_align(self) -> u16 {
        if self.pack_attr { self.n } else { u16::from(self.mode == AlignMode::Packed) }
    }
}

/// A pushed value (clang `PragmaStack::Slot`).
#[derive(Clone, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub(crate) struct PackSlot {
    label: Option<String>,
    value: PackValue,
    /// The pragma that set `value` (none: the default).
    value_loc: Option<Loc>,
    /// The pushing pragma.
    push_loc: Loc,
}

/// The stack and the current value (clang `AlignPackStack`).
#[derive(Clone, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
pub(crate) struct PackStack {
    pub(crate) current: PackValue,
    /// The pragma that set `current` (clang `CurrentPragmaLocation`).
    current_loc: Option<Loc>,
    stack: Vec<PackSlot>,
}

impl PackStack {
    /// clang `PragmaStack::Act` for the pragma at `loc`.
    fn act(&mut self, loc: Loc, action: PackAction, label: Option<&str>, value: PackValue) {
        if action == PackAction::default() {
            self.current = PackValue::default();
            self.current_loc = Some(loc);
            return;
        }
        if action.push {
            self.stack.push(PackSlot {
                label: label.map(str::to_owned),
                value: self.current,
                value_loc: self.current_loc,
                push_loc: loc,
            });
        } else if action.pop {
            let i = match label {
                Some(l) => self.stack.iter().rposition(|s| s.label.as_deref() == Some(l)),
                None => self.stack.len().checked_sub(1),
            };
            if let Some(i) = i {
                self.current = self.stack[i].value;
                self.current_loc = self.stack[i].value_loc;
                self.stack.truncate(i);
            }
        }
        if action.set {
            self.current = value;
            self.current_loc = Some(loc);
        }
    }
}

/// Portable snapshot of the active declaration-affecting pragma state at a
/// point in a translation unit (comparable across `P` and `P'`; WP-3994).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PragmaStateSnapshot {
    /// Active `#pragma pack` / `#pragma options align` top value:
    /// `(align_mode_tag, pack_attr, max_align_bytes)`.
    pub pack: (u8, bool, u16),
    /// Active `#pragma ms_struct` state.
    pub ms_struct: bool,
    /// Active `#pragma GCC visibility` top (`Some(0=default, 1=hidden, 2=protected)`
    /// or `None` when none / suspended by a namespace visibility attribute).
    pub visibility: Option<u32>,
    /// Active `#pragma clang attribute` pushed entries in stack order:
    /// `(namespace, attr_name, match_rules, group_line_digest)`.
    pub clang_attrs: Vec<(Option<String>, String, Vec<u16>, u128)>,
    /// Active `#pragma clang section` names `(bss, data, rodata, relro, text)`.
    pub clang_sections: [Option<Vec<u8>>; 5],
}

/// One pragma-state transition observed by [`Sema`] during parsing, ordered in
/// translation-unit source order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PragmaStateEvent {
    /// Expansion location of the pragma or namespace-visibility boundary.
    pub loc: Loc,
    /// Active declaration-affecting pragma state immediately after this event.
    pub state: PragmaStateSnapshot,
}

fn fnv1a_128(bytes: &[u8]) -> u128 {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let mut h = OFFSET;
    for &b in bytes {
        h ^= u128::from(b);
        h = h.wrapping_mul(PRIME);
    }
    h
}

impl Sema<'_, '_> {
    /// Records the current declaration-affecting pragma state at `loc` when
    /// §19 declaration extents are enabled (zero overhead when off).
    pub(crate) fn record_pragma_state(&mut self, loc: Loc) {
        if !self.ast.decl_extents.is_on() {
            return;
        }
        let sm = self.diags.sm();
        let exp = sm.expansion_loc(loc);
        let at = if exp.is_file() { exp } else { loc };
        if !at.is_file() {
            return;
        }
        let clang_sections = std::array::from_fn(|i| {
            self.clang_sections.0[i].map(|(lit, _)| self.ast.strings.bytes(lit).to_vec())
        });
        let mut clang_attrs = Vec::new();
        for g in &self.pragma_attrs {
            let ns = g.namespace.map(|s| self.ast.symbols().as_str(s).to_owned());
            let g_exp = sm.expansion_loc(g.loc);
            let line_digest = sm.offset_of(g_exp).map_or(0, |(fid, off)| {
                let tail = sm.text(fid).as_bytes().get(off as usize..).unwrap_or(&[]);
                let end = tail.iter().position(|&b| b == b'\n' || b == b'\r').unwrap_or(tail.len());
                fnv1a_128(&tail[..end])
            });
            for e in &g.entries {
                let rules: Vec<u16> = e.rules.iter().map(|&r| r as u16).collect();
                clang_attrs.push((ns.clone(), e.name.clone(), rules, line_digest));
            }
        }
        let state = PragmaStateSnapshot {
            pack: (self.pack.current.mode as u8, self.pack.current.pack_attr, self.pack.current.n),
            ms_struct: self.ms_struct_pragma,
            visibility: self.vis_stack.last().and_then(|top| top.map(|(v, _)| v)),
            clang_attrs,
            clang_sections,
        };
        self.pragma_state_log.push(PragmaStateEvent { loc: at, state });
    }

    /// Consumes and returns the pragma-state transition log recorded during
    /// parsing (empty unless §19 declaration extents were enabled).
    pub fn take_pragma_state_log(&mut self) -> Vec<PragmaStateEvent> {
        std::mem::take(&mut self.pragma_state_log)
    }

    /// `#pragma pack(...)` at `loc` (its `pack` token), parsed by the
    /// parser (clang `PragmaPackHandler`) into `action`, the label and the
    /// alignment; clang's `ActOnPragmaPack`.
    pub fn act_on_pragma_pack(
        &mut self,
        loc: Loc,
        action: PackAction,
        label: Option<&str>,
        align: Option<PackAlignArg>,
    ) {
        let mode = self.pack.current.mode;
        let mut n = 0u16;
        if let Some(a) = align {
            // pack(0) is pack() for the value; any other value must be
            // a power of two up to 16.
            match a {
                PackAlignArg::Int(Some(v)) if v == 0 || (v.is_power_of_two() && v <= 16) => {
                    n = u16::try_from(v).unwrap_or(0);
                }
                _ => {
                    let d = self.diag(DiagId::sema_pragma_pack_invalid_alignment, loc);
                    self.emit(d);
                    return;
                }
            }
        }
        if action.show {
            let shown = match self.pack.current.max_field_align() {
                0 => 8,
                v => v,
            };
            let d = self.diag(DiagId::sema_pragma_pack_show, loc).arg(u32::from(shown));
            self.emit(d);
        }
        if action.pop {
            if align.is_some() && label.is_some() {
                let d = self.diag(DiagId::sema_pragma_pack_pop_identifier_and_alignment, loc);
                self.emit(d);
            }
            if self.pack.stack.is_empty() {
                let d =
                    self.diag(DiagId::sema_pragma_pop_failed, loc).arg("pack").arg("stack empty");
                self.emit(d);
            }
        }
        self.pack.act(loc, action, label, PackValue { mode, pack_attr: true, n });
        self.record_pragma_state(loc);
    }

    /// `#pragma options align=k` / `#pragma align=k` at `loc` (the
    /// `options` / `align` token); clang `ActOnPragmaOptionsAlign`.
    pub fn act_on_pragma_options_align(&mut self, kind: OptionsAlign, loc: Loc) {
        let push_set = PackAction { set: true, push: true, ..PackAction::default() };
        let (action, mode) = match kind {
            OptionsAlign::Native | OptionsAlign::Power => (push_set, AlignMode::Native),
            OptionsAlign::Natural => (push_set, AlignMode::Natural),
            OptionsAlign::Packed => (push_set, AlignMode::Packed),
            OptionsAlign::Mac68k => {
                let d = self.diag(DiagId::sema_pragma_options_align_mac68k_unsupported, loc);
                self.emit(d);
                return;
            }
            OptionsAlign::Reset => {
                let cur = self.pack.current;
                let pop = PackAction { pop: true, ..PackAction::default() };
                if !self.pack.stack.is_empty() {
                    (pop, AlignMode::Native)
                } else if cur.mode != AlignMode::Native || cur.pack_attr {
                    (PackAction::default(), AlignMode::Native)
                } else {
                    let d = self
                        .diag(DiagId::sema_pragma_options_align_reset_failed, loc)
                        .arg("stack empty");
                    self.emit(d);
                    return;
                }
            }
        };
        self.pack.act(loc, action, None, PackValue { mode, pack_attr: false, n: 0 });
        self.record_pragma_state(loc);
    }

    /// The end of the translation unit: every push without its pop
    /// (clang `DiagnoseUnterminatedPragmaAlignPack`), the innermost
    /// first; when the value in effect is the default, the innermost
    /// also notes the pragma that reset it.
    pub(crate) fn diagnose_unterminated_pragma_pack(&mut self) {
        let reset = (self.pack.current == PackValue::default()).then_some(self.pack.current_loc);
        let slots: Vec<Loc> = self.pack.stack.iter().rev().map(|s| s.push_loc).collect();
        for (i, push) in slots.into_iter().enumerate() {
            let mut d = self.diag(DiagId::sema_pragma_pack_no_pop_eof, push);
            if i == 0
                && let Some(Some(at)) = reset
            {
                d = d.with_note(self.diag(DiagId::note_pragma_pack_pop_instead_reset, at));
            }
            self.emit(d);
        }
    }
}
