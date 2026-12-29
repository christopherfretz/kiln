//! The differential proof of the emission query (spec/abi.md "Emission
//! query", WP-3867): `kiln_abi::emission::EmissionQuery` answers what
//! code generation does.
//!
//! Every C++ file of the test corpus's `tests/codegen` and
//! `tests/conformance` directories that kiln accepts and that needs no
//! header is lowered at `-O0` (and at `-O1` when it uses `extern
//! template`, `gnu_inline` or `always_inline`, where
//! `available_externally` copies appear). A test that imports named
//! modules (`//@ module:` lines) is lowered with its interface units as
//! in-memory sources, and each interface unit is lowered as a unit of
//! its own (importing the units listed before it). For every function and every
//! dynamic class of the unit, the answer of `fn_emission` /
//! `vtable_emission` is compared with the symbols of the module:
//!
//! - a symbol that is only declared and referenced, or defined
//!   `available_externally`, answers `Elsewhere` ("every undefined
//!   reference to a C++ entity's symbol answers Elsewhere");
//! - a symbol the module defines answers neither `Elsewhere` nor
//!   `NoSymbol`;
//! - `Always` means the module defines the symbol (one of a structor's
//!   variants);
//! - every symbol the module defines has the linkage the answer implies
//!   (`OnUse(Internal)` internal, `OnUse(ModuleImplementation)` external,
//!   other `OnUse` `linkonce_odr` or, GNU
//!   `weak`, `weak`; `Always(WeakOdr)` `weak_odr`, `Always(Weak)` `weak`,
//!   `Always(Strong)` external);
//! - a member of an implicit instantiation never answers `Unknown`;
//! - the functions with a `constructor` or `destructor` attribute that
//!   `Emit::emitted_at_definition` holds for are in `llvm.global_ctors`
//!   and `llvm.global_dtors` in the order of their ids.
//!
//! On the way the unit symbols (spec/abi.md "Unit symbols", WP-6773) are
//! asked for every unit and every compiler that is modelled, which must
//! not panic, and compared with the module: a function that is `Always`
//! defined and is given a name has that symbol, and a symbol without an
//! `Ok` row belongs to a unit with a row that says why.
//!
//! Any disagreement fails the test. `KILN_EMISSION_FILE=<substring>`
//! restricts the run to matching paths and prints every answer;
//! `KILN_EMISSION_EXTRA=<path>[:<path>...]` adds preprocessed units from
//! outside the corpus (`clang++ -E -P` of code including the standard
//! library).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kiln_abi::emission::{
    Always, Elsewhere, Emission, EmissionOpts, EmissionQuery, Emit, NoSymbol, OnUse, Unknown,
};
use kiln_abi::mangle::{self, AnonIds, Structor};
use kiln_abi::startup::{CtorDtorFunction, ctor_dtor_functions};
use kiln_abi::unit_symbols::{Compiler, Reason, Role, Subject, UnitSymbol, unit_symbols};
use kiln_abi::{Arch, Target};
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::{Ast, DeclId};
use kiln_codegen::{CodegenOptions, emit_with_debug};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_llvm::{Linkage, Module};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_preprocessed};
use kiln_pp::{ModuleOptions, PpOptions, Preprocessor};
use kiln_sema::stack_guard::{DEFAULT_STACK_SIZE, StackGuard};
use kiln_source::SourceManager;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Interner;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn cpp_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            cpp_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "cpp") {
            out.push(p);
        }
    }
}

/// The `//@ args:` words of a corpus file.
fn args_of(src: &str) -> Vec<&str> {
    src.lines()
        .filter_map(|l| l.strip_prefix("//@ args:"))
        .flat_map(str::split_whitespace)
        .collect()
}

/// Syntax-only clang-parity tests (`docs/status/deviations.md`: `EscClass::Tolerate`
/// non-`constexpr` out-of-line defaulted comparisons and untracked external non-inline
/// `undefined_use_tracked` constructors) that leave runtime calls to `NoSymbol(Immediate)`
/// functions and fail to link at `-O0`, matching clang and GCC.
const UNLINKABLE_IMMEDIATE: [&str; 1] = ["immediate-escalating-used-before-defined-tolerated"];

/// One translation unit to lower: its path, its text, and the module
/// interface units it may import, in dependency order (`(name, text)`,
/// given to the preprocessor as in-memory sources).
struct Input {
    path: PathBuf,
    src: String,
    /// The test's `//@ args:` words.
    args: Vec<String>,
    modules: Vec<(String, String)>,
}

/// The `//@ module: <name>=<path>` units of test `p`, read; `None` when
/// one is outside the corpus (a `%{...}` placeholder) or unreadable, or
/// includes a header.
fn module_units(p: &Path, src: &str) -> Option<Vec<(String, PathBuf, String)>> {
    let mut out = Vec::new();
    for l in src.lines() {
        let Some(m) = l.strip_prefix("//@ module:") else { continue };
        let (name, rel) = m.trim().split_once('=')?;
        if rel.contains("%{") {
            return None;
        }
        let path = p.parent()?.join(rel);
        let text = std::fs::read_to_string(&path).ok()?;
        if text.contains("#include") {
            return None;
        }
        out.push((name.to_owned(), path, text));
    }
    Some(out)
}

fn inputs() -> Vec<Input> {
    let root = repo_root().join("tests");
    let mut files = Vec::new();
    cpp_files(&root.join("codegen"), &mut files);
    cpp_files(&root.join("conformance"), &mut files);
    let filter = std::env::var("KILN_EMISSION_FILE").ok();
    let mut out = Vec::new();
    // Each interface unit once per list of units before it.
    let mut units_seen: FxHashSet<(PathBuf, usize)> = FxHashSet::default();
    for p in files {
        if filter.as_deref().is_some_and(|f| !p.to_string_lossy().contains(f)) {
            continue;
        }
        if UNLINKABLE_IMMEDIATE.iter().any(|u| p.to_string_lossy().contains(u)) {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(&p) else { continue };
        let with_modules = src.contains("//@ module:");
        if src.contains("#include")
            || (!with_modules && src.contains("import "))
            || src.contains("//@ header-unit")
            || src.contains("//@ expect: compile-fail")
            || src.contains("//@ expect: ice")
            || src.contains("//@ expect: pp")
            // A known kiln failure (an xfail repro).
            || src.contains("//@ xfail(kiln):")
            || src.contains("//@ xfail:")
        {
            continue;
        }
        // A pinned foreign target or a non-default language.
        let args = args_of(&src);
        if args.iter().any(|a| {
            (a.starts_with("--target=") && !a.contains("aarch64") && !a.contains("x86_64"))
                || a.starts_with("-x")
                || a.starts_with("-fms")
        }) {
            continue;
        }
        let Some(units) = module_units(&p, &src) else { continue };
        let mut modules = Vec::new();
        for (i, (name, path, text)) in units.into_iter().enumerate() {
            // The interface unit itself, importing the units listed
            // before it, with the test's arguments.
            if units_seen.insert((path.clone(), i)) {
                out.push(Input {
                    path: path.clone(),
                    src: text.clone(),
                    args: args.iter().map(|&a| a.to_owned()).collect(),
                    modules: modules.clone(),
                });
            }
            modules.push((name, text));
        }
        let args = args.iter().map(|&a| a.to_owned()).collect();
        out.push(Input { path: p, src, args, modules });
    }
    // Further preprocessed units (`clang++ -E -P` of code that includes
    // the standard library), outside the corpus.
    for p in std::env::var("KILN_EMISSION_EXTRA").iter().flat_map(|v| std::env::split_paths(v)) {
        let src = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        out.push(Input { path: p, src, args: Vec::new(), modules: Vec::new() });
    }
    out
}

/// What the module says about one symbol.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Sym {
    /// Defined (a function body, an alias, an initialized global), not
    /// `available_externally`.
    Defined,
    /// Referenced without a definition here: a declaration some
    /// instruction or initializer names, or an `available_externally`
    /// copy.
    Undefined,
    /// Declared but never named (no symbol in the object file).
    Unreferenced,
}

/// How often each `@name` appears in the module text.
fn mentions(text: &str) -> FxHashMap<&str, usize> {
    let mut out: FxHashMap<&str, usize> = FxHashMap::default();
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'@' {
            i += 1;
            continue;
        }
        i += 1;
        let (start, end) = if b.get(i) == Some(&b'"') {
            let s = i + 1;
            let e = text[s..].find('"').map_or(b.len(), |n| s + n);
            (s, e)
        } else {
            let s = i;
            let mut e = s;
            while e < b.len() && (b[e].is_ascii_alphanumeric() || b"_.$-".contains(&b[e])) {
                e += 1;
            }
            (s, e)
        };
        if end > start {
            *out.entry(&text[start..end]).or_default() += 1;
        }
        i = end.max(i);
    }
    out
}

/// The symbol table of `m`, each with whether it is a data global (a
/// variable or a vtable) rather than a function or an alias, and its
/// linkage.
fn symbols(m: &Module) -> FxHashMap<String, (Sym, bool, Linkage)> {
    let text = m.to_text();
    let refs = mentions(&text);
    let mut out = FxHashMap::default();
    let state = |name: &str, declaration: bool, linkage: Linkage| {
        if linkage == Linkage::AvailableExternally {
            Sym::Undefined
        } else if !declaration {
            Sym::Defined
        } else if refs.get(name).copied().unwrap_or(0) >= 2 {
            Sym::Undefined
        } else {
            Sym::Unreferenced
        }
    };
    for (_, f) in m.functions() {
        out.insert(
            f.name().to_owned(),
            (state(f.name(), f.is_declaration(), f.linkage), false, f.linkage),
        );
    }
    for g in m.global_ids() {
        let g = m.global(g);
        out.insert(
            g.name().to_owned(),
            (state(g.name(), g.initializer().is_none(), g.linkage), true, g.linkage),
        );
    }
    for a in m.alias_ids() {
        let a = m.alias(a);
        out.insert(a.name().to_owned(), (state(a.name(), false, a.linkage), false, a.linkage));
    }
    out
}

/// The symbols of function `f` (each structor variant).
fn fn_symbols(ast: &Ast, anon: &mut AnonIds, f: DeclId) -> Vec<String> {
    match ast.decls.get(f).kind() {
        DeclKind::CXXConstructor => [Structor::Complete, Structor::Base]
            .into_iter()
            .map(|v| mangle::mangle_structor(ast, anon, f, v))
            .collect(),
        DeclKind::CXXDestructor => [Structor::Complete, Structor::Base, Structor::Deleting]
            .into_iter()
            .map(|v| mangle::mangle_structor(ast, anon, f, v))
            .collect(),
        _ => vec![mangle::mangle_decl(ast, anon, f)],
    }
}

#[derive(Default)]
struct Tally {
    checked: usize,
    defined: usize,
    undefined: usize,
    vtables: usize,
    unknown: usize,
    linkages: usize,
    /// `Elsewhere(ImportedModuleUnit)` answers.
    imported: usize,
    /// `Unknown(Module)` answers.
    unknown_module: usize,
    /// Rows of the unit symbols asked, and names of them found in the
    /// module.
    symbol_rows: usize,
    symbols_named: usize,
    /// The functions with a `constructor` or `destructor` attribute that
    /// the query says are emitted at their definition.
    at_definition: Vec<String>,
}

impl Tally {
    fn count_module(&mut self, a: Emission) {
        self.imported += usize::from(a == Emission::Elsewhere(Elsewhere::ImportedModuleUnit));
        self.unknown_module += usize::from(a == Emission::Unknown(Unknown::Module));
    }
}

/// Compares the answers with the module; returns the disagreements.
fn compare(ast: &Ast, m: &Module, tally: &mut Tally, verbose: bool) -> Vec<String> {
    let syms = symbols(m);
    let mut anon = AnonIds::default();
    let o = EmissionOpts::default();
    let em = Emit::new(ast, o);
    let mut bad = Vec::new();
    let mut checked = Vec::new();
    for d in ast.decls.ids() {
        if ast.first(d) != d {
            continue;
        }
        let kind = ast.decls.get(d).kind();
        if kind.is_function() && ast.decls.function(d).is_some() {
            let a = ast.fn_emission(d, o);
            tally.count_module(a);
            if matches!(a, Emission::Unknown(_)) {
                tally.unknown += 1;
                // Being an instantiation is never the reason: an invalid
                // one (a failed deduction's) or one with a multiversioning
                // attribute answers for that.
                if em.is_implicit_instantiation(d)
                    && matches!(a, Emission::Unknown(Unknown::NoTemplateLink))
                {
                    bad.push(format!(
                        "{}: {a:?} for a member of an implicit instantiation",
                        mangle::decl_name(ast, d)
                    ));
                }
                continue;
            }
            // Nothing dependent has a name to look up. A function a template
            // only redeclares has one (WP-5913): its answer is compared.
            let named = !em.is_templated(d)
                && ast.redecls_of(d).any(|r| !ast.decls.get(r).has(DeclFlags::DEPENDENT_CTX));
            if matches!(a, Emission::NoSymbol(NoSymbol::Incomplete))
                || matches!(a, Emission::NoSymbol(NoSymbol::Dependent)) && !named
            {
                continue;
            }
            checked.push((a, false, fn_symbols(ast, &mut anon, d), d));
        } else if matches!(kind, DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization) {
            let a = ast.vtable_emission(d, o);
            tally.count_module(a);
            if matches!(a, Emission::NoSymbol(_) | Emission::Unknown(_)) {
                tally.unknown += usize::from(matches!(a, Emission::Unknown(_)));
                continue;
            }
            tally.vtables += 1;
            checked.push((
                a,
                true,
                vec![mangle::mangle_class_special(ast, &mut anon, "_ZTV", d)],
                d,
            ));
        }
    }
    // A symbol two entities share (an asm label spelling another
    // entity's name, a block-scope redeclaration not chained to its
    // namespace-scope declaration): the definition is the other's.
    let mut owners: FxHashMap<&str, usize> = FxHashMap::default();
    for (_, _, names, _) in &checked {
        for n in names {
            *owners.entry(n.as_str()).or_default() += 1;
        }
    }
    for (answer, vtable, names, d) in &checked {
        let found: Vec<Option<(Sym, bool, Linkage)>> =
            names.iter().map(|n| syms.get(n.as_str()).copied()).collect();
        // A function's name on a variable (an `extern "C"` variable
        // spelled as a mangled name) is the variable's symbol.
        let foreign = found.iter().any(|f| f.is_some_and(|(_, data, _)| data != *vtable));
        let states: Vec<Option<Sym>> = found.iter().map(|f| f.map(|(s, _, _)| s)).collect();
        if verbose {
            eprintln!("  {names:?}: {answer:?} {states:?}");
        }
        let shared =
            foreign || names.iter().any(|n| owners.get(n.as_str()).copied().unwrap_or(0) > 1);
        let defined = states.contains(&Some(Sym::Defined));
        let undefined = states.contains(&Some(Sym::Undefined));
        tally.checked += 1;
        tally.defined += usize::from(defined);
        tally.undefined += usize::from(undefined);
        let elsewhere = matches!(answer, Emission::Elsewhere(_));
        // A builtin lowered to a library call (`__atomic_load`) names the
        // runtime's function, which shares the builtin's name.
        let builtin = matches!(answer, Emission::NoSymbol(NoSymbol::Builtin));
        let why = if undefined && !elsewhere && !builtin {
            Some("referenced but not defined")
        } else if defined && !shared && (elsewhere || matches!(answer, Emission::NoSymbol(_))) {
            Some("defined")
        } else if matches!(answer, Emission::Always(_)) && !defined {
            Some("not defined")
        } else {
            None
        };
        if let Some(why) = why {
            bad.push(format!("{}: answer {answer:?}, symbol {why} ({states:?})", names[0]));
            continue;
        }
        // The linkage of every variant the module defines.
        if shared {
            continue;
        }
        let Some(want) = expected_linkage(ast, &em, *answer, *vtable, *d) else { continue };
        for (n, f) in names.iter().zip(&found) {
            if let Some((Sym::Defined, _, got)) = *f {
                tally.linkages += 1;
                if got != want {
                    bad.push(format!("{n}: answer {answer:?}, linkage {got:?}, expected {want:?}"));
                }
            }
        }
    }
    bad
}

/// The linkage answer `a` implies for the symbols of `d` that the module
/// defines (spec/abi.md "Emission query"): `OnUse(Internal)` internal,
/// `OnUse(ModuleImplementation)` external, any other `OnUse`
/// `linkonce_odr` (`weak` with GNU `weak`),
/// `Always(WeakOdr)` `weak_odr`, `Always(Weak)` `weak`, `Always(Strong)`
/// external; `Always(Retained)` that of its definition's answer.
fn expected_linkage(
    ast: &Ast,
    em: &Emit<'_>,
    a: Emission,
    vtable: bool,
    d: DeclId,
) -> Option<Linkage> {
    Some(match a {
        Emission::OnUse(OnUse::Internal) => Linkage::Internal,
        Emission::OnUse(OnUse::ModuleImplementation) | Emission::Always(Always::Strong) => {
            Linkage::External
        }
        Emission::OnUse(_) if !vtable && ast.is_weak_decl(d) => Linkage::Weak,
        Emission::OnUse(_) => Linkage::LinkOnceOdr,
        Emission::Always(Always::WeakOdr) => Linkage::WeakOdr,
        Emission::Always(Always::Weak) => Linkage::Weak,
        Emission::Always(Always::Retained) => {
            if vtable {
                return Some(Linkage::LinkOnceOdr);
            }
            let def = ast
                .redecls_of(d)
                .find(|&r| ast.decls.function(r).is_some_and(|f| f.body.is_some()))?;
            match em.definition(def) {
                Emission::Always(Always::Retained) => return None,
                x => return expected_linkage(ast, em, x, vtable, d),
            }
        }
        Emission::Elsewhere(_) | Emission::NoSymbol(_) | Emission::Unknown(_) => return None,
    })
}

/// Lower `src` at optimization level `opt` and compare; `Err` names why
/// kiln rejected it.
fn check(input: &Input, opt: u8, tally: &mut Tally, verbose: bool) -> Result<Vec<String>, String> {
    let args: Vec<&str> = input.args.iter().map(String::as_str).collect();
    let arch = if args.iter().any(|a| a.starts_with("--target=x86_64")) {
        Arch::X86_64
    } else {
        Arch::AArch64
    };
    let exceptions = !args.contains(&"-fno-exceptions");
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", input.src.clone()).map_err(|e| format!("{e:?}"))?;
    // The module interface units, as in-memory sources the import
    // builds (spec/modules.md §2 item 0).
    let mut module_buffers = Vec::new();
    for (name, text) in &input.modules {
        let f = sm
            .add_virtual(&format!("{}.cppm", name.replace(':', "-")), text.clone())
            .map_err(|e| format!("{e:?}"))?;
        module_buffers.push((name.clone(), f));
    }
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(arch);
    let opts = ParseOptions { exceptions, static_init_facts: true, ..ParseOptions::default() };
    let mut ppo = PpOptions::new(opts.std);
    ppo.char8 = opts.char8;
    ppo.reflection = opts.reflection;
    ppo.parser_pragmas = true;
    ppo.modules = Some(ModuleOptions { module_buffers, ..ModuleOptions::default() });
    let mut pp = Preprocessor::new(&sm, &engine, &interner, ppo);
    pp.enter_main_file(file);
    let (mut tu, _pp) = parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        target.clone(),
        &opts,
        ConstexprLimits::default(),
    );
    assert_eq!(tu.ast.static_plain_mismatches(), 0);
    if let Some(d) = sink.take().into_iter().find(|d| d.level >= Level::Error) {
        return Err(d.message);
    }
    let opts = CodegenOptions {
        source_filename: "t.cpp".to_owned(),
        exceptions,
        ident: "kiln".to_owned(),
        opt_level: opt,
        ..CodegenOptions::default()
    };
    let rows = unit_symbols(&tu.ast, Compiler::clang(22));
    tally.symbol_rows += rows.len();
    for c in [Compiler::clang(19), Compiler::gnu(13), Compiler::gnu(14), Compiler::gnu(16)] {
        tally.symbol_rows += unit_symbols(&tu.ast, c).len();
    }
    let (m, _) = emit_with_debug(&mut tu.ast, &mut tu.oven, &target, &opts, Some(&sm));
    let m = m.map_err(|e| format!("codegen: {e}"))?;
    let mut bad = compare(&tu.ast, &m, tally, verbose);
    bad.extend(compare_unit_symbols(&tu.ast, &m, &rows, tally));
    bad.extend(compare_ctor_order(&tu.ast, &m, tally));
    Ok(bad)
}

/// Compares `Emit::emitted_at_definition` with the module: the functions it
/// holds for are in `llvm.global_ctors` and `llvm.global_dtors`, among
/// themselves in the order of their ids.
fn compare_ctor_order(ast: &Ast, m: &Module, tally: &mut Tally) -> Vec<String> {
    let functions = ctor_dtor_functions(Emit::new(ast, EmissionOpts::default()));
    if functions.is_empty() {
        return Vec::new();
    }
    let text = m.to_text();
    let listed = |list: &str| -> Vec<&str> {
        let line = text.lines().find(|l| l.starts_with(list)).unwrap_or_default();
        let names = line.split("ptr @").skip(1);
        names.filter_map(|n| n.split([',', ' ']).next()).map(|n| n.trim_matches('"')).collect()
    };
    let mut anon = AnonIds::default();
    let mut named = |of: &dyn Fn(&CtorDtorFunction) -> bool| -> Vec<String> {
        let chosen = functions.iter().filter(|f| f.at_definition && of(f));
        chosen.map(|f| mangle::mangle_decl(ast, &mut anon, f.decl)).collect()
    };
    let mut bad = Vec::new();
    for (list, want) in [
        ("@llvm.global_ctors", named(&|f| f.constructor.is_some())),
        ("@llvm.global_dtors", named(&|f| f.destructor.is_some())),
    ] {
        let mut got = listed(list);
        got.retain(|n| want.iter().any(|w| w == n));
        if got != want {
            bad.push(format!("{list}: {got:?}, at their definition {want:?}"));
        }
    }
    tally.at_definition.extend(named(&|_| true));
    bad
}

/// Compares the unit symbols `rows` with the module; returns the
/// disagreements.
fn compare_unit_symbols(
    ast: &Ast,
    m: &Module,
    rows: &[UnitSymbol],
    tally: &mut Tally,
) -> Vec<String> {
    // The roles that are not computed, a module's initializer and what the
    // compiler calls by itself.
    const OTHER: [&str; 14] = [
        "_ZTV",
        "_ZTT",
        "_ZTI",
        "_ZTS",
        "_ZTC",
        "_ZTh",
        "_ZTv",
        "_ZTc",
        "_ZGR",
        "_ZTA",
        "_ZGI",
        "_ZSt9terminatev",
        "_Z25handle_contract_violation",
        "_ZNSt9contracts41invoke_default_contract_violation_handler",
    ];
    let syms = symbols(m);
    let em = Emit::new(ast, EmissionOpts::default());
    let mut bad = Vec::new();
    let mut named: FxHashSet<&[u8]> = FxHashSet::default();
    for (subject, role, name) in rows {
        let Ok(name) = name else { continue };
        named.insert(name.as_bytes());
        // Module names are text; a label that is none answers a Reason.
        let found = std::str::from_utf8(name.as_bytes())
            .is_ok_and(|n| syms.contains_key(n) || syms.contains_key(format!("\u{1}{n}").as_str()));
        tally.symbols_named += usize::from(found);
        if let (Subject::Decl(d), Role::Declaration) = (*subject, role)
            && ast.decls.get(d).kind().is_function()
            && matches!(em.function(d), Emission::Always(_))
            && !found
        {
            bad.push(format!("unit symbols: {name:?} is not in the module"));
        }
    }
    let explained = rows.iter().any(|(_, role, n)| {
        let computed = matches!(
            role,
            Role::Declaration
                | Role::StructorVariant(_)
                | Role::StaticLocal
                | Role::Guard
                | Role::TlsWrapper
                | Role::TlsInit
        );
        computed
            && matches!(
                n,
                Err(Reason::NotComputed | Reason::KnownDivergence | Reason::Unmangleable)
            )
    });
    // A name with a dot is a part of a function (`f.resume`).
    for n in syms.keys().filter(|n| n.starts_with("_Z") && !n.contains('.')) {
        if !explained && !named.contains(n.as_bytes()) && !OTHER.iter().any(|t| n.starts_with(t)) {
            bad.push(format!("unit symbols: {n} of the module has no row"));
        }
    }
    bad
}

#[test]
fn emission_query_matches_emitted_symbols_on_corpus() {
    let inputs = inputs();
    let verbose = std::env::var_os("KILN_EMISSION_FILE").is_some();
    let next = AtomicUsize::new(0);
    let modules = AtomicUsize::new(0);
    let skipped = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    let total = Mutex::new(Tally::default());
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
    std::thread::scope(|s| {
        for _ in 0..threads {
            std::thread::Builder::new()
                // Deep templates and long expressions recurse: the driver's
                // compile thread (1 GiB of address space, with the guard
                // that turns exhaustion into a diagnostic).
                .stack_size(DEFAULT_STACK_SIZE)
                .spawn_scoped(s, || {
                    StackGuard::install(DEFAULT_STACK_SIZE);
                    let mut tally = Tally::default();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(input) = inputs.get(i) else { break };
                        let (path, src) = (&input.path, &input.src);
                        let o1 = ["extern template", "gnu_inline", "always_inline"]
                            .iter()
                            .any(|k| src.contains(k));
                        for opt in if o1 { &[0u8, 1][..] } else { &[0u8][..] } {
                            if verbose {
                                eprintln!("{} -O{opt}:", path.display());
                            }
                            let r = check(input, *opt, &mut tally, verbose);
                            if verbose {
                                eprintln!("done {} -O{opt}", path.display());
                            }
                            match r {
                                Ok(bad) => {
                                    modules.fetch_add(1, Ordering::Relaxed);
                                    let mut f = failures.lock().expect("lock");
                                    f.extend(
                                        bad.into_iter()
                                            .map(|b| format!("{} -O{opt}: {b}", path.display())),
                                    );
                                }
                                Err(e) => {
                                    if verbose {
                                        eprintln!("skipped {}: {e}", path.display());
                                    }
                                    skipped.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                    }
                    let mut t = total.lock().expect("lock");
                    t.checked += tally.checked;
                    t.defined += tally.defined;
                    t.undefined += tally.undefined;
                    t.vtables += tally.vtables;
                    t.unknown += tally.unknown;
                    t.linkages += tally.linkages;
                    t.imported += tally.imported;
                    t.unknown_module += tally.unknown_module;
                    t.symbol_rows += tally.symbol_rows;
                    t.symbols_named += tally.symbols_named;
                    t.at_definition.extend(tally.at_definition);
                })
                .expect("spawn");
        }
    });
    let failures = failures.into_inner().expect("lock");
    let t = total.into_inner().expect("lock");
    let modules = modules.into_inner();
    eprintln!(
        "emission query: {modules} modules from {} files ({} lowerings skipped); {} entities \
         checked ({} defined, {} referenced undefined, {} vtables), {} unknown, {} linkages \
         compared; {} imported-unit and {} unknown-module answers; {} unit-symbol rows, {} \
         named in the module; {} constructor or destructor functions emitted at their \
         definition",
        inputs.len(),
        skipped.into_inner(),
        t.checked,
        t.defined,
        t.undefined,
        t.vtables,
        t.unknown,
        t.linkages,
        t.imported,
        t.unknown_module,
        t.symbol_rows,
        t.symbols_named,
        t.at_definition.len()
    );
    assert!(
        failures.is_empty(),
        "{} emission answer(s) disagree with the emitted symbols:\n{}",
        failures.len(),
        failures.join("\n")
    );
    if std::env::var_os("KILN_EMISSION_FILE").is_none() {
        assert!(modules >= 3000, "only {modules} modules compared");
        assert!(t.undefined >= 1000 && t.defined >= 10000, "too few symbols checked");
        assert!(t.linkages >= 10000, "too few linkages compared");
        assert!(t.imported >= 100, "too few imported-unit answers");
        assert!(t.symbols_named >= 10000, "too few unit symbols compared");
        assert!(t.at_definition.len() >= 10, "too few constructor functions compared");
    }
}

/// Which `constructor` functions are emitted at their definition, each form
/// between two of a namespace and with uses that code generation meets
/// first. [`compare_ctor_order`] compares the order with the module.
#[test]
fn the_functions_emitted_at_their_definition() {
    // `C` stands for the attribute, `b` is the function asked for.
    let at_definition = [
        "C void b() {}",
        "C inline void b() {}",
        "C void b(); void b() {}",
        "C static void b() {}",
        "namespace { C void b() {} }",
        "namespace n { inline namespace m { C inline void b() {} } }",
        "extern \"C\" { C void b() {} }",
        "extern \"C\" C void b() {}",
        "C __attribute__((weak)) void b() {}",
        "template<class T> void b(T) {} template<> C void b(int) {}",
        "struct S { static void b(); }; C void S::b() {}",
        "struct S { C friend void b(); }; void b() {}",
        "struct S { C static void b() {} };",
        "struct S { C void b() {} };",
        "struct S { C virtual void b() {} };",
        "struct S { struct In { C static void b() {} }; };",
        "struct S { struct In; }; struct S::In { C static void b() {} };",
        "template<class T> struct S; template<> struct S<int> { C static void b() {} };",
        "typedef struct { C static void b() {} } S;",
        "namespace { struct S { C static void b() {} }; }",
        "void f() { struct L { C static void b() {} }; }",
        "inline auto f() { struct { C void b() {} } x; return x; } void g() { f().b(); }",
        "struct S { void f() { struct L { C static void b() {} }; } };",
        "struct S { friend void f() { struct L { C static void b() {} }; } };",
        "void f() { struct L { void g() { struct M { C static void b() {} }; } }; }",
    ];
    let elsewhere = [
        // Emitted where they are first used.
        "struct S { C friend void b(S *) {} }; void f(S *s) { b(s); }",
        "template<class T> struct S { C friend void b(S *) {} }; void f(S<int> *s) { b(s); }",
        "template<class T> C void b(T) {} void f() { b(1); }",
        "template<class T> struct S { C static void b() {} }; void f() { S<int>::b(); }",
        "void f() { auto b = [] C {}; b(); }",
        // The rule does not say.
        "struct S { C operator int() { return 1; } }; int f(S &s) { return s; }",
        "template<class T> C void b(T) {} template void b(int);",
        // Not emitted.
        "C __attribute__((gnu_inline)) inline void b() {}",
        "auto v = [] { struct L { C static void b() {} }; };",
    ];
    let mut wrong = Vec::new();
    for (forms, wanted) in [(&at_definition[..], 3), (&elsewhere[..], 2)] {
        for form in forms {
            for attribute in ["constructor", "destructor", "constructor(200)"] {
                let attribute = format!("__attribute__(({attribute})) ");
                let src =
                    format!("C void a() {{}} {form} C inline void z() {{}} void u() {{ z(); }}")
                        .replace("C ", &attribute)
                        .replace(&format!("\"{attribute}"), "\"C ");
                let (path, args) = (PathBuf::new(), vec!["--target=x86_64".to_owned()]);
                let input = Input { path, src, args, modules: Vec::new() };
                let mut tally = Tally::default();
                match check(&input, 0, &mut tally, false) {
                    Ok(bad) => wrong.extend(bad.into_iter().map(|b| format!("{form}: {b}"))),
                    Err(e) => wrong.push(format!("{form}: {e}")),
                }
                if tally.at_definition.len() != wanted {
                    wrong.push(format!("{form}: {:?}", tally.at_definition));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
