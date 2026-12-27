//! What a unit's attributes do to the names of g++.
//!
//! g++ writes some attributes into a name, ignores others clang has a name
//! for, and clang the other way round. An attribute is taken to leave the
//! name alone only where a differential test says so ([`NEUTRAL`]); any
//! other one on an entity, a scope or a type refuses the names it is in.

use kiln_ast::Ast;
use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::{DeclId, QualType, RawId, TypeId};
use kiln_ast::types::{CallConv, ExcSpec, FuncInfo, TypeAttrKind, TypeView};
use kiln_source::fx::FxHashSet;

use crate::layout::props::attrs;
use crate::mangle;

/// The attributes that leave the names of g++ alone, each in a program of
/// the differential test.
const NEUTRAL: &[AttrKind] = &[
    AttrKind::ALIGNED,
    AttrKind::DEPRECATED,
    AttrKind::MAYBE_UNUSED,
    AttrKind::NODISCARD,
    AttrKind::NORETURN,
    AttrKind::NO_UNIQUE_ADDRESS,
    AttrKind::ALWAYS_INLINE,
    AttrKind::NOINLINE,
    AttrKind::PACKED,
    AttrKind::USED,
    AttrKind::UNUSED,
    AttrKind::WEAK,
    AttrKind::VISIBILITY,
    AttrKind::SECTION,
    AttrKind::FORMAT,
    AttrKind::CONST,
    AttrKind::PURE,
    AttrKind::COLD,
    AttrKind::HOT,
    AttrKind::ASM_LABEL,
    AttrKind::MALLOC,
    AttrKind::ALLOC_SIZE,
    AttrKind::ALLOC_ALIGN,
    AttrKind::ASSUME_ALIGNED,
    AttrKind::MAY_ALIAS,
    AttrKind::NONNULL,
    AttrKind::RETURNS_NONNULL,
    AttrKind::RETURNS_TWICE,
    AttrKind::GNU_INLINE,
    AttrKind::ARTIFICIAL,
    AttrKind::GSL_OWNER,
    AttrKind::GSL_POINTER,
];

/// The attributes the walk of a name looks at by itself.
const WALKED: &[AttrKind] = &[AttrKind::ABI_TAG, AttrKind::ENABLE_IF, AttrKind::PASS_OBJECT_SIZE];

/// The attributes g++ 13 to 16 write into the name of a function type and
/// the parser does not know. They leave no node, only their spelling.
const UNSEEN_OF_FUNCTION_TYPES: &[&str] =
    &["transaction_safe", "transaction_unsafe", "no_callee_saved_registers"];

/// The one they write into the name of any type.
const UNSEEN_OF_TYPES: &[&str] = &["strub"];

/// The attributes of a unit that a name of g++ may depend on.
#[derive(Default)]
pub(super) struct Marks {
    /// The declarations (first ones) with an attribute that is not known to
    /// leave a name alone.
    attributed: FxHashSet<DeclId>,
    /// Those with an abi tag.
    tagged: FxHashSet<DeclId>,
    /// Those whose first declaration lacks the abi tag a later one has.
    tagged_late: FxHashSet<DeclId>,
    /// Some function type has such an attribute. A template argument has
    /// lost it, so that no function type is told apart from it.
    pub(super) function_types: bool,
    /// Some type of any kind has.
    pub(super) types: bool,
}

impl Marks {
    /// The marks of unit `ast`.
    pub(super) fn of(ast: &Ast) -> Marks {
        let mut m = Marks {
            function_types: UNSEEN_OF_FUNCTION_TYPES.iter().any(|w| is_spelled(ast, w)),
            types: UNSEEN_OF_TYPES.iter().any(|w| is_spelled(ast, w)),
            ..Marks::default()
        };
        for d in ast.decls.ids() {
            m.declaration(ast, d);
        }
        for i in 1..=ast.types.len() {
            if let Some(t) = u32::try_from(i).ok().and_then(<TypeId as RawId>::from_raw) {
                m.type_node(ast, t);
            }
        }
        m
    }

    fn declaration(&mut self, ast: &Ast, d: DeclId) {
        let first = ast.first(d);
        for a in attrs(ast, d) {
            if a.kind == AttrKind::ABI_TAG {
                self.tagged.insert(first);
                if d != first && !attrs(ast, first).any(|a| a.kind == AttrKind::ABI_TAG) {
                    self.tagged_late.insert(first);
                }
            }
            if is_neutral(a) {
                continue;
            }
            match ast.decls.get(d).kind() {
                // Of a parameter: the function's.
                DeclKind::ParmVar => match ast.decls.get(d).ctx() {
                    Some(f) if mangle::is_function_kind(ast.decls.get(f).kind()) => {
                        self.attributed.insert(ast.first(f));
                    }
                    _ => self.function_types = true,
                },
                // The type a name has is not told apart from others.
                DeclKind::Typedef | DeclKind::TypeAlias => self.types = true,
                _ => {
                    self.attributed.insert(first);
                }
            }
        }
    }

    fn type_node(&mut self, ast: &Ast, t: TypeId) {
        match ast.types.view(t) {
            // The attribute `nothrow` makes a `noexcept` type for clang only.
            TypeView::Function(p)
                if !is_told_apart(p.info()) || ast.types.exc_spec(&p) == ExcSpec::NothrowAttr =>
            {
                self.function_types = true;
            }
            TypeView::Attributed { kind, equivalent, .. } => match kind {
                TypeAttrKind::NoReturn => {}
                TypeAttrKind::CallingConv
                    if ast.types.proto(equivalent).is_some_and(|p| {
                        p.info().cc() == CallConv::Win64 && is_told_apart(p.info())
                    }) => {}
                TypeAttrKind::CallingConv => self.function_types = true,
                TypeAttrKind::Nonnull
                | TypeAttrKind::Nullable
                | TypeAttrKind::NullUnspecified
                | TypeAttrKind::NullableResult
                | TypeAttrKind::NoDeref
                | TypeAttrKind::LifetimeBound
                | TypeAttrKind::Other
                | TypeAttrKind::Aligned => self.types = true,
            },
            _ => {}
        }
    }

    /// Whether `d`, or what it is instantiated from, has an attribute that
    /// is not known to leave its name alone.
    pub(super) fn has_attribute(&self, ast: &Ast, d: DeclId) -> bool {
        any_source(ast, &self.attributed, d)
    }

    /// Whether the abi tag of `d` is one of the member of a class template,
    /// which the compilers copy at different times, or was not on the first
    /// declaration.
    pub(super) fn has_doubtful_tag(&self, ast: &Ast, d: DeclId) -> bool {
        if any_source(ast, &self.tagged_late, d) {
            return true;
        }
        let first = ast.first(d);
        // A specialization is the member when its template is one.
        let member = ast.spec_info(first).map_or(first, |(_, s)| s.template);
        ast.instantiated_from(member).is_some() && any_source(ast, &self.tagged, d)
    }

    /// Whether `d` or what it is instantiated from has an abi tag.
    pub(super) fn has_tag(&self, ast: &Ast, d: DeclId) -> bool {
        any_source(ast, &self.tagged, d)
    }
}

/// Whether the unit spells the attribute `word`, or anything else that is
/// written like it. An interner that is shared may have the word from
/// another unit, which refuses more names and gives no wrong one.
fn is_spelled(ast: &Ast, word: &str) -> bool {
    let symbols = ast.symbols();
    symbols.get(word).is_some() || symbols.get(&format!("__{word}__")).is_some()
}

/// Whether `set` has `d`, its template or what they are instantiated from.
fn any_source(ast: &Ast, set: &FxHashSet<DeclId>, d: DeclId) -> bool {
    if set.is_empty() {
        return false;
    }
    let mut seen = FxHashSet::default();
    let mut work = vec![d];
    while let Some(d) = work.pop() {
        let d = ast.first(d);
        if !seen.insert(d) {
            continue;
        }
        if set.contains(&d) {
            return true;
        }
        if let Some((_, s)) = ast.spec_info(d) {
            work.extend([s.template, s.from]);
        }
        work.extend(ast.template_info(d).and_then(|i| i.pattern));
        work.extend(ast.described_template(d));
        work.extend(ast.instantiated_from(d));
    }
    false
}

fn is_neutral(a: &AttrNode) -> bool {
    NEUTRAL.contains(&a.kind)
        || WALKED.contains(&a.kind)
        || (a.flags & AttrNode::IMPLICIT != 0 && a.kind == AttrKind::NOTHROW)
}

/// Whether a function type of `info` has no attribute but `noreturn`.
pub(super) fn is_plain(info: FuncInfo) -> bool {
    info.cc() == CallConv::Default && is_told_apart(info)
}

/// Whether the attributes of a function type of `info` stay in it wherever it
/// is: `ms_abi` does, also in a template argument, and refuses that type
/// alone.
fn is_told_apart(info: FuncInfo) -> bool {
    matches!(info.cc(), CallConv::Default | CallConv::Win64)
        && info.regparm().is_none()
        && !info.no_caller_saved_regs()
        && info.sme() == 0
        && info.param_abis() == 0
        && !info.no_proto()
}

/// Whether the function type `q` of a declaration is written with an
/// attribute that is not known to leave the name alone.
pub(super) fn is_attributed(ast: &Ast, mut q: QualType) -> bool {
    for _ in 0..64 {
        q = match ast.types.view(q.ty()) {
            TypeView::Function(p) => return !is_plain(p.info()),
            TypeView::Attributed { kind: TypeAttrKind::NoReturn, equivalent, .. } => equivalent,
            TypeView::Attributed { .. } => return true,
            TypeView::Paren(t)
            | TypeView::Typedef { underlying: t, .. }
            | TypeView::Using { underlying: t, .. }
            | TypeView::Elaborated { named: t, .. } => t,
            _ => return ast.types.proto(q).is_some_and(|p| !is_plain(p.info())),
        };
    }
    true
}
