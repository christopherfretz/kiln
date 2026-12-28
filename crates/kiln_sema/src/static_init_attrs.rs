//! What a client of the plain promise (spec/ast.md §25.7, WP-5787) may
//! leave out of account: the attributes, pragmas and file-scope `asm`
//! texts known to leave the address and the constant value of a function
//! or variable alone, in every modelled compiler. Each list is closed.
//! What is not on it takes the promise away, so a name nobody looked at
//! costs an answer and never makes a wrong one.

use kiln_ast::attr::{AttrKind, AttrNode, AttrSyntax, UnitEffects, normalize_attr_name};
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::ExprKind;
use kiln_ast::{AttrId, DeclId, ExprId};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::declspec::{DeclSpec, Declarator};

/// The harmless attributes kiln keeps (spec/ast.md §25.7 has the reason
/// for each).
const HARMLESS: [AttrKind; 38] = [
    // Warnings and notes for tools.
    AttrKind::DEPRECATED,
    AttrKind::MAYBE_UNUSED,
    AttrKind::UNUSED,
    AttrKind::NODISCARD,
    AttrKind::ANALYZER_NORETURN,
    AttrKind::NONSTRING,
    // What a call does, and how a function is compiled.
    AttrKind::NORETURN,
    AttrKind::ALWAYS_INLINE,
    AttrKind::NOINLINE,
    AttrKind::CONST,
    AttrKind::PURE,
    AttrKind::COLD,
    AttrKind::HOT,
    AttrKind::NOTHROW,
    AttrKind::FORMAT,
    AttrKind::MALLOC,
    AttrKind::ALLOC_SIZE,
    AttrKind::ALLOC_ALIGN,
    AttrKind::ASSUME_ALIGNED,
    AttrKind::NONNULL,
    AttrKind::RETURNS_NONNULL,
    AttrKind::RETURNS_TWICE,
    AttrKind::LEAF,
    AttrKind::FLATTEN,
    AttrKind::MIN_VECTOR_WIDTH,
    AttrKind::ARTIFICIAL,
    AttrKind::NODEBUG,
    // The symbol's name, scope or alignment.
    AttrKind::USED,
    AttrKind::VISIBILITY,
    AttrKind::ABI_TAG,
    AttrKind::EXCLUDE_FROM_EXPLICIT_INSTANTIATION,
    AttrKind::INTERNAL_LINKAGE,
    AttrKind::GNU_INLINE,
    AttrKind::BUILTIN,
    AttrKind::ALIGNED,
    // Asked for on its own: it takes the address away, not the value.
    AttrKind::ASM_LABEL,
    // How a variable is initialized and destroyed.
    AttrKind::REQUIRE_CONSTANT_INIT,
    AttrKind::NO_DESTROY,
];

const HARMLESS_WORDS: usize = 5;

/// [`HARMLESS`] as one bit per kind.
const HARMLESS_SET: [u64; HARMLESS_WORDS] = {
    let mut set = [0; HARMLESS_WORDS];
    let mut i = 0;
    while i < HARMLESS.len() {
        let k = HARMLESS[i].0;
        set[(k / 64) as usize] |= 1 << (k % 64);
        i += 1;
    }
    set
};

/// The harmless attributes kiln does not keep, or drops when its check
/// fails, by normalized name.
const HARMLESS_NAMES: &[&str] = &[
    "access",
    "acquire_capability",
    "acquire_shared_capability",
    "always_inline",
    "artificial",
    "cold",
    "const",
    "deprecated",
    "externally_visible",
    "format",
    "format_arg",
    "hot",
    "leaf",
    "malloc",
    "maybe_unused",
    "no_icf",
    "no_specializations",
    "no_thread_safety_analysis",
    "noclone",
    "nodiscard",
    "noinline",
    "noipa",
    "nonnull",
    "nonstring",
    "noreturn",
    "nothrow",
    "optimize",
    "pure",
    "release_capability",
    "release_shared_capability",
    "requires_capability",
    "returns_nonnull",
    "scoped_lockable",
    "sentinel",
    "try_acquire_capability",
    "try_acquire_shared_capability",
    "unused",
    "used",
    "visibility",
    "warn_unused_result",
];

/// Whether an attribute of kind `k` is harmless.
pub(crate) fn is_harmless(k: AttrKind) -> bool {
    HARMLESS_SET.get(usize::from(k.0 / 64)).is_some_and(|w| w & (1 << (k.0 % 64)) != 0)
}

/// The harmless pragmas by their first word; `GCC` and `clang` have
/// [`HARMLESS_SCOPED`], `omp` has [`HARMLESS_OMP`]. The preprocessor's own
/// (`once`, `message`, `GCC poison` ...) do not reach the parser.
const HARMLESS_PRAGMAS: &[&str] = &[
    "STDC",
    "align",
    "bss_seg",
    "code_seg",
    "comment",
    "const_seg",
    "data_seg",
    "endregion",
    "float_control",
    "intrinsic",
    "mark",
    "ms_struct",
    "nounroll",
    "nounroll_and_jam",
    "options",
    "pack",
    "region",
    "section",
    "unroll",
    "unroll_and_jam",
    "unused",
    "warning",
];

/// The harmless pragmas after `GCC` and `clang`. What `clang attribute`
/// adds is on the declarations it applies to.
const HARMLESS_SCOPED: &[(&str, &str)] = &[
    ("GCC", "aarch64"),
    ("GCC", "diagnostic"),
    ("GCC", "ivdep"),
    ("GCC", "nounroll"),
    ("GCC", "novector"),
    ("GCC", "optimize"),
    ("GCC", "pop_options"),
    ("GCC", "push_options"),
    ("GCC", "reset_options"),
    ("GCC", "target"),
    ("GCC", "unroll"),
    ("GCC", "visibility"),
    ("clang", "__debug"),
    ("clang", "attribute"),
    ("clang", "diagnostic"),
    ("clang", "fp"),
    ("clang", "loop"),
    ("clang", "max_tokens_here"),
    ("clang", "max_tokens_total"),
    ("clang", "optimize"),
    ("clang", "section"),
];

/// The OpenMP directives that belong to a statement.
const HARMLESS_OMP: &[&str] = &[
    "atomic",
    "barrier",
    "cancel",
    "cancellation",
    "critical",
    "distribute",
    "flush",
    "for",
    "loop",
    "masked",
    "master",
    "ordered",
    "parallel",
    "section",
    "sections",
    "simd",
    "single",
    "target",
    "task",
    "taskgroup",
    "taskloop",
    "taskwait",
    "taskyield",
    "teams",
];

/// What `#pragma first second ...` of the unit takes away.
pub fn pragma_effect(first: &str, second: &str) -> UnitEffects {
    let harmless = match first {
        // By the symbol's name in the object file, which can name an
        // entity kiln's lookup does not find. A `#pragma weak` that is
        // understood is Sema's ([`Sema::unit_effects`]).
        "weak" | "redefine_extname" => return UnitEffects::ADDRESSES,
        "GCC" | "clang" => HARMLESS_SCOPED.contains(&(first, second)),
        "omp" => HARMLESS_OMP.contains(&second),
        _ => HARMLESS_PRAGMAS.contains(&first),
    };
    if harmless { UnitEffects::NONE } else { UnitEffects::ALL }
}

/// Whether a file-scope `asm` text only makes symbols global (`.globl`,
/// `.global`): libstdc++'s `<iostream>` has one.
fn is_harmless_asm(text: &[u8]) -> bool {
    let name = |b: &u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'$');
    text.split(|b| matches!(b, b'\n' | b';')).all(|line| {
        let mut words = line.split(|b| matches!(b, b' ' | b'\t')).filter(|w| !w.is_empty());
        match (words.next(), words.next(), words.next()) {
            (None, ..) => true,
            (Some(b".globl" | b".global"), Some(symbol), None) => symbol.iter().all(name),
            _ => false,
        }
    })
}

impl Sema<'_, '_> {
    /// Notes what the pragmas of the unit's text take away.
    pub fn note_pragma_effects(&mut self, effects: UnitEffects) {
        self.ast.attrs.add_unit_effects(effects);
    }

    /// Notes file-scope `asm(string)`.
    pub(crate) fn note_file_scope_asm(&mut self, string: ExprId) {
        let literal = (self.ast.exprs.get(string).kind() == ExprKind::StringLiteral)
            .then(|| self.ast.exprs.string_lit(string));
        if !literal.is_some_and(|s| is_harmless_asm(self.ast.strings.bytes(s))) {
            self.ast.attrs.add_unit_effects(UnitEffects::ADDRESSES);
        }
    }

    /// What stands for an attribute that kiln does not keep: a transient
    /// node without a name ([`AttrKind::TRIAGED`]), unless it is harmless.
    /// Where a declaration drops it, the declaration is marked
    /// ([`Self::note_dropped_attrs`]).
    pub(crate) fn dropped_attr(
        &mut self,
        syntax: AttrSyntax,
        name: Symbol,
        loc: Loc,
    ) -> Option<AttrId> {
        let known = {
            let s = self.ast.symbols().as_str(name);
            HARMLESS_NAMES.binary_search(&normalize_attr_name(s)).is_ok()
        };
        if known || syntax == AttrSyntax::Keyword {
            return None;
        }
        let node = AttrNode { kind: AttrKind::TRIAGED, syntax, flags: 0, loc, a: 0, b: 0 };
        Some(self.ast.attrs.push(node))
    }

    /// Whether `a` is a marker for an attribute that kiln did not keep.
    /// The parser retains its written extent but must not publish the
    /// marker as the item's attribute id.
    pub fn is_dropped_attr(&self, a: AttrId) -> bool {
        let n = self.ast.attrs.get(a);
        n.kind == AttrKind::TRIAGED && n.a == 0
    }

    /// What can happen to any declaration of the unit, whatever its own
    /// attributes say. A `#pragma weak` that found no declaration can name
    /// one by its symbol, which g++ matches and this compiler does not.
    pub(crate) fn unit_effects(&self) -> UnitEffects {
        let e = self.ast.attrs.unit_effects();
        if self.ambient().weak_pending.is_empty() { e } else { e.with(UnitEffects::ADDRESSES) }
    }

    /// Whether attribute `a` is off the lists.
    pub(crate) fn is_unlisted_attr(&self, a: AttrId) -> bool {
        let n = self.ast.attrs.get(a);
        if n.kind != AttrKind::TRIAGED {
            return !is_harmless(n.kind);
        }
        crate::attr_subjects::name_of(n).is_none_or(|n| HARMLESS_NAMES.binary_search(&n).is_err())
    }

    /// Marks declaration `d` if one of the `written` attributes is off the
    /// lists and not among the `kept` ones ([`kiln_ast::attr::AttrArena::mark_dropped`]).
    pub(crate) fn note_dropped_attrs(&mut self, d: DeclId, written: &[AttrId], kept: &[AttrId]) {
        // An attribute of a type says nothing about its objects' addresses.
        let kind = self.ast.decls.get(d).kind();
        if !(kind.is_function()
            || matches!(
                kind,
                DeclKind::Var
                    | DeclKind::VarTemplate
                    | DeclKind::VarTemplateSpecialization
                    | DeclKind::VarTemplatePartialSpecialization
                    | DeclKind::FunctionTemplate
            ))
        {
            return;
        }
        if written.iter().any(|&a| !kept.contains(&a) && self.is_unlisted_attr(a)) {
            self.ast.attrs.mark_dropped(d);
        }
    }

    /// Marks declaration `to`, declared by `ds` and `d`, if something
    /// written on it is off the lists and did not reach it.
    #[inline]
    pub(crate) fn note_lost_attrs(&mut self, to: DeclId, ds: &DeclSpec, d: &Declarator) {
        // The two lists: `check_decl_attrs`, which every caller runs before,
        // has marked `to` for each attribute it dropped. Most callers keep
        // from it what goes into the type (a calling convention, `mode`):
        // only the comparison here with what was attached finds that.
        if d.asm_label.is_some() || !d.attrs.is_empty() || !ds.attrs.is_empty() {
            self.note_written_attrs(to, ds, d);
        }
    }

    /// [`Self::note_lost_attrs`] of a declaration with attributes or a label.
    fn note_written_attrs(&mut self, to: DeclId, ds: &DeclSpec, d: &Declarator) {
        self.note_lost_label(to, d);
        if !ds.attrs.iter().chain(&d.attrs).any(|&a| self.is_unlisted_attr(a)) {
            return;
        }
        let kept: Vec<AttrId> = self.ast.lists.iter(self.ast.attrs.of_decl(to)).collect();
        self.note_dropped_attrs(to, &ds.attrs, &kept);
        self.note_dropped_attrs(to, &d.attrs, &kept);
    }

    /// Marks declaration `to` if the `asm` label of `d` is not recorded.
    pub(crate) fn note_lost_label(&mut self, to: DeclId, d: &Declarator) {
        if d.asm_label.is_some() && !self.ast.decls.cold.asm_label.contains(self.ast.first(to)) {
            self.ast.attrs.mark_dropped(to);
        }
    }

    /// Whether an attribute of `ds` or `d` makes one of several versions
    /// of a function.
    pub(crate) fn has_version_attr(&self, ds: &DeclSpec, d: &Declarator) -> bool {
        let version = |&a: &AttrId| crate::fmv::is_fmv_kind(self.ast.attrs.get(a).kind);
        ds.attrs.iter().chain(&d.attrs).any(version)
    }

    /// Whether declaration `d` itself carries, or lost, an attribute off
    /// the lists.
    pub(crate) fn has_own_unlisted_attr(&self, d: DeclId) -> bool {
        self.ast.attrs.has_dropped(d)
            || self
                .ast
                .lists
                .iter::<AttrId>(self.ast.attrs.of_decl(d))
                .any(|a| self.is_unlisted_attr(a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_sorted_and_closed() {
        assert!(HARMLESS_NAMES.is_sorted() && HARMLESS_PRAGMAS.is_sorted());
        assert!(HARMLESS_SCOPED.is_sorted() && HARMLESS_OMP.is_sorted());
        let listed = (0..=u16::MAX).filter(|&k| is_harmless(AttrKind(k))).count();
        assert_eq!(listed, HARMLESS.len());
    }

    #[test]
    fn asm_texts() {
        for ok in ["", " ", ".globl _Zx", ".global a.b$1\n\t.globl c;", ".globl a\n"] {
            assert!(is_harmless_asm(ok.as_bytes()), "{ok:?}");
        }
        for bad in [
            ".weak a",
            ".globl a; .weak a",
            ".globl a\n.weak a",
            ".globl a, b",
            ".globl",
            ".globl a b",
            ".globlx a",
            ".globl a\\@",
            "a:",
            ".globl a # b",
            ".globl a\r.weak a",
        ] {
            assert!(!is_harmless_asm(bad.as_bytes()), "{bad:?}");
        }
    }

    #[test]
    fn pragmas() {
        let ok = [("pack", ""), ("GCC", "target"), ("omp", "parallel"), ("STDC", "FENV_ACCESS")];
        for (a, b) in ok {
            assert_eq!(pragma_effect(a, b), UnitEffects::NONE, "{a} {b}");
        }
        assert_eq!(pragma_effect("weak", "x"), UnitEffects::ADDRESSES);
        assert_eq!(pragma_effect("redefine_extname", "x"), UnitEffects::ADDRESSES);
        let bad = [
            ("init_seg", ""),
            ("omp", "threadprivate"),
            ("omp", "declare"),
            ("nosuch", ""),
            ("GCC", "nosuch"),
            ("clang", "target"),
            ("scalar_storage_order", "default"),
            ("", ""),
        ];
        for (a, b) in bad {
            assert_eq!(pragma_effect(a, b), UnitEffects::ALL, "{a} {b}");
        }
    }
}
