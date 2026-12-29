//! Mode-specific grammar and the union of supported builtin and macro names.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use kiln_ast::decl::builtin as bi;
use kiln_ast::types::BuiltinType;
use kiln_lex::Std;
use kiln_source::symbol::{Interner, Symbol};

use super::{NameClass, lookups};
use crate::ParseOptions;
use crate::keywords::{ALTERNATIVE_TOKENS, KeywordMode};

type Index = BTreeMap<String, BTreeSet<NameClass>>;

fn grammar(mode: KeywordMode) -> Index {
    let symbols = Interner::new();
    let kw = mode.table(&symbols);
    let mut names = Index::new();
    for i in 0..symbols.len() {
        let sym = Symbol::from_index(i as u32);
        let name = sym.as_str(&symbols);
        if !kw.is_ident(sym) {
            names.entry(name.into()).or_default().insert(NameClass::Keyword);
        }
        if kw.builtin(sym).is_some() || (kw.get(sym).is_some() && name.starts_with("__builtin_")) {
            names.entry(name.into()).or_default().insert(NameClass::Builtin);
        }
    }
    if mode.c.is_none() {
        for (name, _) in ALTERNATIVE_TOKENS {
            names.entry(name.into()).or_default().insert(NameClass::AlternativeToken);
        }
        let mut context = vec!["final", "override"];
        if mode.std >= Std::Cxx20 {
            context.extend(["import", "module"]);
        }
        if mode.contracts {
            context.extend(["pre", "post"]);
        }
        for name in context {
            names.entry(name.into()).or_default().insert(NameClass::ContextualKeyword);
        }
    }
    names
}

// Keep only the most recent mode per thread. The number of spellings
// queried must not grow this cache or the unit's interner.
fn with_grammar<T>(options: &ParseOptions, f: impl FnOnce(&Index) -> T) -> T {
    thread_local! {
        static LAST: RefCell<Option<(KeywordMode, Index)>> = const { RefCell::new(None) };
    }
    let mode = KeywordMode {
        std: options.std,
        c: options.c,
        gnu: options.gnu,
        compat: options.clang_compat,
        contracts: options.contracts.unwrap_or(options.std >= Std::Cxx26),
        char8: options.char8.unwrap_or(options.std >= Std::Cxx20),
    };
    LAST.with_borrow_mut(|last| {
        if last.as_ref().is_some_and(|(prev, _)| *prev != mode) {
            *last = None;
        }
        f(&last.get_or_insert_with(|| (mode, grammar(mode))).1)
    })
}

static LOOKUPS: LazyLock<Index> = LazyLock::new(|| {
    let mut names = Index::new();
    for row in lookups() {
        names.entry(row.spelling.into()).or_default().insert(row.class);
    }
    names
});

static COMMON: LazyLock<Index> = LazyLock::new(|| {
    let mut names = Index::new();
    let mut add = |name: &str, class| {
        names.entry(name.into()).or_default().insert(class);
    };
    for name in [
        "__func__",
        "__FUNCTION__",
        "__PRETTY_FUNCTION__",
        "__builtin_va_list",
        "__int128_t",
        "__uint128_t",
        "__size_t",
        "__signed_size_t",
        "__ptrdiff_t",
        "__va_list",
        "__va_list_tag",
        "__stack",
        "__gr_top",
        "__vr_top",
        "__gr_offs",
        "__vr_offs",
        "gp_offset",
        "fp_offset",
        "overflow_arg_area",
        "reg_save_area",
    ] {
        add(name, NameClass::PredefinedIdentifier);
    }
    for ty in BuiltinType::ALL {
        if ty.is_sizeless() || ty == BuiltinType::MFloat8 {
            add(ty.name(), NameClass::PredefinedIdentifier);
        }
    }
    for (name, _) in kiln_pp::Builtin::ALL {
        add(name, NameClass::PredefinedMacro);
    }
    // Union of resource/predefines and flag, target and version deltas.
    for name in include_str!("predefines.txt").split_ascii_whitespace() {
        add(name, NameClass::PredefinedMacro);
    }
    for name in ["defined", "__VA_ARGS__", "__VA_OPT__"] {
        add(name, NameClass::ContextualKeyword);
    }
    functions(add);
    names
});

fn functions(mut add: impl FnMut(&str, NameClass)) {
    for table in [
        bi::ALL,
        bi::INT_MEM,
        bi::LIBM,
        bi::ATOMIC,
        bi::SYNC,
        bi::CORO,
        bi::CHECKED,
        bi::EXTRA,
        bi::F128,
        bi::FLOATN,
        bi::F16_INTR,
        bi::F16_LIBM,
        bi::C_MATH_INTR,
        bi::C_MATH_LIB,
        bi::LIBC_FWD,
        bi::LIB,
    ] {
        for info in table {
            add(info.name, NameClass::Builtin);
        }
    }
    for row in bi::neon::rows() {
        add(row.info.name, NameClass::Builtin);
    }
    for row in bi::x86::rows() {
        add(row.info.name, NameClass::Builtin);
    }
    for i in 0..bi::arm::len() {
        if let Some(row) = bi::arm::row(bi::arm::BASE + i as u32) {
            add(row.info.name, NameClass::Builtin);
        }
    }
    for name in kiln_ast::sve::builtin_names() {
        add(&name, NameClass::Builtin);
    }
    for name in ["__rdtsc", "__builtin_common_type"] {
        add(name, NameClass::Builtin);
    }
    for row in kiln_sema::templ::builtins::table::TABLE {
        add(row.name, NameClass::Builtin);
    }
    for name in kiln_pp::table_keys(kiln_pp::FeatureTable::Builtin) {
        // Feature queries also recognize functions which have no lowering.
        // Leave mode-sensitive traits and transforms to the parser table.
        if kiln_ast::expr::TypeTrait::from_name(name).is_none()
            && kiln_sema::templ::builtins::table::transform_by_name(name).is_none()
        {
            add(name, NameClass::Builtin);
        }
    }
}

pub(super) fn classes(spelling: &str, options: &ParseOptions) -> BTreeSet<NameClass> {
    let mut set = with_grammar(options, |index| index.get(spelling).cloned().unwrap_or_default());
    for index in [&*COMMON, &*LOOKUPS] {
        if let Some(classes) = index.get(spelling) {
            set.extend(classes);
        }
    }
    if spelling.starts_with(lookups::UBSAN_PREFIX) {
        set.insert(NameClass::SpecialDeclaration);
    }
    set
}

/// The grammar, builtin, predefined identifier and macro table for a unit.
/// A name with several meanings has one entry for each.
pub fn meanings(options: &ParseOptions) -> impl Iterator<Item = (String, NameClass)> {
    let mut names = with_grammar(options, Clone::clone);
    for (name, classes) in &*COMMON {
        names.entry(name.clone()).or_default().extend(classes);
    }
    names
        .into_iter()
        .flat_map(|(name, classes)| classes.into_iter().map(move |c| (name.clone(), c)))
}
