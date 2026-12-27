//! What attributes do to a name of g++.
//!
//! g++ writes some attributes into a name (`abi_tag`, `sysv_abi`, `strub`),
//! clang others (`enable_if`, `pass_object_size`), and some change which
//! function a name is given to (`target_clones`). So an entity has a name for
//! g++ only when each attribute it can depend on is one of [`NEUTRAL`], which
//! the pinned program `neutral_attributes` has in full.
//!
//! An abi tag is refused with the others. Where g++ writes one that follows
//! from a type is not where clang does: on a static local beside a parameter
//! with the tag, but not in a function whose name has it; on a variable
//! template of a class, but not of a namespace; and never for the deduced
//! result of a function template.

use kiln_ast::Ast;
use kiln_ast::attr::AttrKind;
use kiln_ast::decl::DeclFlags;
use kiln_ast::ids::DeclId;
use kiln_source::fx::FxHashSet;

use crate::layout::props;

/// The attributes that leave a name of g++ as the mangler writes it: those
/// neither writes, whether g++ knows them or not.
const NEUTRAL: [AttrKind; 58] = [
    AttrKind::ALIGNED,
    AttrKind::ALLOC_ALIGN,
    AttrKind::ALLOC_SIZE,
    AttrKind::ALWAYS_INLINE,
    AttrKind::ANNOTATE,
    AttrKind::ARTIFICIAL,
    AttrKind::ASM_LABEL,
    AttrKind::ASSUME_ALIGNED,
    AttrKind::BUILTIN,
    AttrKind::COLD,
    AttrKind::CONST,
    AttrKind::CONSTRUCTOR,
    AttrKind::DEPRECATED,
    AttrKind::DESTRUCTOR,
    AttrKind::DIAGNOSE_IF,
    AttrKind::ERROR,
    AttrKind::EXCLUDE_FROM_EXPLICIT_INSTANTIATION,
    AttrKind::FLATTEN,
    AttrKind::FORMAT,
    AttrKind::GNU_INLINE,
    AttrKind::GSL_OWNER,
    AttrKind::GSL_POINTER,
    AttrKind::HOT,
    AttrKind::INIT_PRIORITY,
    AttrKind::LEAF,
    AttrKind::LIFETIMEBOUND,
    AttrKind::MALLOC,
    AttrKind::MAY_ALIAS,
    AttrKind::MAYBE_UNUSED,
    AttrKind::MODE,
    AttrKind::NOCOMMON,
    AttrKind::NODEBUG,
    AttrKind::NODISCARD,
    AttrKind::NOESCAPE,
    AttrKind::NOINLINE,
    AttrKind::NONNULL,
    AttrKind::NORETURN,
    AttrKind::NOTHROW,
    AttrKind::NO_INSTRUMENT_FUNCTION,
    AttrKind::NO_SANITIZE,
    AttrKind::NO_STACK_PROTECTOR,
    AttrKind::OPTNONE,
    AttrKind::PACKED,
    AttrKind::PREFERRED_NAME,
    AttrKind::PURE,
    AttrKind::REQUIRE_CONSTANT_INIT,
    AttrKind::RETAIN,
    AttrKind::RETURNS_NONNULL,
    AttrKind::RETURNS_TWICE,
    AttrKind::SECTION,
    AttrKind::TLS_MODEL,
    AttrKind::TRIVIAL_ABI,
    AttrKind::TYPE_VISIBILITY,
    AttrKind::UNAVAILABLE,
    AttrKind::UNUSED,
    AttrKind::USED,
    AttrKind::VISIBILITY,
    AttrKind::WEAK,
];

/// The attributes g++ writes into a function type and of which the syntax
/// tree has no trace.
const OF_FUNCTION_TYPES: [&str; 4] =
    ["no_callee_saved_registers", "sysv_abi", "transaction_safe", "transaction_unsafe"];

/// Whether each attribute of `d` and of what it is made from, their
/// redeclarations and parameters included, is one of [`NEUTRAL`]: of its
/// template, of the partial or explicit specialization, and of the member of
/// a class template. Which of these an entity has the tags of differs between
/// the versions.
pub(super) fn are_neutral(ast: &Ast, d: DeclId) -> bool {
    let alone = |d: DeclId| {
        !ast.decls.get(d).has(DeclFlags::HAS_ATTRS)
            || props::attrs(ast, d).all(|a| NEUTRAL.contains(&a.kind))
    };
    let mut next = vec![d];
    let mut seen = FxHashSet::default();
    while let Some(d) = next.pop() {
        let first = ast.first(d);
        if !seen.insert(first) {
            continue;
        }
        for r in ast.redecls_of(first) {
            let parameters = ast.decls.function(r).map(|f| f.params);
            let mut parameters = parameters.into_iter().flat_map(|l| ast.lists.iter::<DeclId>(l));
            if !alone(r) || !parameters.all(alone) {
                return false;
            }
            next.extend(ast.template_info(r).and_then(|t| t.pattern));
        }
        if let Some((_, s)) = ast.spec_info(first) {
            next.extend([s.template, s.from]);
        }
        next.extend(ast.instantiated_from(first));
        next.extend(ast.described_template(first));
    }
    true
}

/// Whether the unit may have an attribute g++ writes into every type
/// (`strub`). Kiln drops it, so the word is looked for.
pub(super) fn may_mark_types(ast: &Ast) -> bool {
    is_spelled(ast, "strub")
}

/// Whether the unit may have an attribute g++ writes into function types and
/// kiln does not keep.
pub(super) fn may_mark_function_types(ast: &Ast) -> bool {
    OF_FUNCTION_TYPES.iter().any(|word| is_spelled(ast, word))
}

/// Whether the unit has the identifier `word` or `__word__`.
fn is_spelled(ast: &Ast, word: &str) -> bool {
    let symbols = ast.symbols();
    symbols.get(word).is_some() || symbols.get(&format!("__{word}__")).is_some()
}
