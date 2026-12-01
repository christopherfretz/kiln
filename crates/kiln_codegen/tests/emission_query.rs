//! The differential proof of the emission query (spec/abi.md "Emission
//! query", WP-3867): `kiln_abi::emission::EmissionQuery` answers what
//! code generation does.
//!
//! Every C++ file of the test corpus's `tests/codegen` and
//! `tests/conformance` directories that kiln accepts and that needs no
//! header is lowered at `-O0` (and at `-O1` when it uses `extern
//! template`, `gnu_inline` or `always_inline`, where
//! `available_externally` copies appear). For every function and every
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
//! - a member of an implicit instantiation never answers `Unknown`.
//!
//! Any disagreement fails the test. `KILN_EMISSION_FILE=<substring>`
//! restricts the run to matching paths and prints every answer.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kiln_abi::emission::{Emission, EmissionOpts, EmissionQuery, Emit, NoSymbol};
use kiln_abi::mangle::{self, AnonIds, Structor};
use kiln_abi::{Arch, Target};
use kiln_ast::decl::DeclKind;
use kiln_ast::{Ast, DeclId};
use kiln_codegen::{CodegenOptions, emit_with_debug};
use kiln_diag::{DiagEngine, DiagOptions, Level, MemorySink};
use kiln_llvm::{Linkage, Module};
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_source::SourceManager;
use kiln_source::fx::FxHashMap;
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

fn inputs() -> Vec<(PathBuf, String)> {
    let root = repo_root().join("tests");
    let mut files = Vec::new();
    cpp_files(&root.join("codegen"), &mut files);
    cpp_files(&root.join("conformance"), &mut files);
    let filter = std::env::var("KILN_EMISSION_FILE").ok();
    let mut out = Vec::new();
    for p in files {
        if filter.as_deref().is_some_and(|f| !p.to_string_lossy().contains(f)) {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(&p) else { continue };
        if src.contains("#include")
            || src.contains("import ")
            || src.contains("//@ module")
            || src.contains("//@ expect: compile-fail")
            || src.contains("//@ expect: ice")
            || src.contains("//@ expect: pp")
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
        out.push((p, src));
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

/// The symbol table of `m`.
fn symbols(m: &Module) -> FxHashMap<String, Sym> {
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
        out.insert(f.name().to_owned(), state(f.name(), f.is_declaration(), f.linkage));
    }
    for g in m.global_ids() {
        let g = m.global(g);
        out.insert(g.name().to_owned(), state(g.name(), g.initializer().is_none(), g.linkage));
    }
    for a in m.alias_ids() {
        let a = m.alias(a);
        out.insert(a.name().to_owned(), state(a.name(), false, a.linkage));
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
}

/// Compares the answers with the module; returns the disagreements.
fn compare(ast: &Ast, m: &Module, tally: &mut Tally, verbose: bool) -> Vec<String> {
    let syms = symbols(m);
    let mut anon = AnonIds::default();
    let o = EmissionOpts::default();
    let em = Emit::new(ast, o);
    let mut bad = Vec::new();
    for d in ast.decls.ids() {
        if ast.first(d) != d {
            continue;
        }
        let kind = ast.decls.get(d).kind();
        let (answer, names) = if kind.is_function() && ast.decls.function(d).is_some() {
            let a = ast.fn_emission(d, o);
            if matches!(a, Emission::Unknown(_)) {
                tally.unknown += 1;
                if em.is_implicit_instantiation(d) {
                    bad.push(format!(
                        "{}: {a:?} for a member of an implicit instantiation",
                        mangle::decl_name(ast, d)
                    ));
                }
                continue;
            }
            if matches!(a, Emission::NoSymbol(NoSymbol::Dependent)) {
                continue;
            }
            (a, fn_symbols(ast, &mut anon, d))
        } else if matches!(kind, DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization) {
            let a = ast.vtable_emission(d, o);
            if matches!(a, Emission::NoSymbol(_) | Emission::Unknown(_)) {
                tally.unknown += usize::from(matches!(a, Emission::Unknown(_)));
                continue;
            }
            tally.vtables += 1;
            (a, vec![mangle::mangle_class_special(ast, &mut anon, "_ZTV", d)])
        } else {
            continue;
        };
        let states: Vec<Option<Sym>> = names.iter().map(|n| syms.get(n.as_str()).copied()).collect();
        if verbose {
            eprintln!("  {names:?}: {answer:?} {states:?}");
        }
        let defined = states.contains(&Some(Sym::Defined));
        let undefined = states.contains(&Some(Sym::Undefined));
        tally.checked += 1;
        tally.defined += usize::from(defined);
        tally.undefined += usize::from(undefined);
        let elsewhere = matches!(answer, Emission::Elsewhere(_));
        let why = if undefined && !elsewhere {
            Some("referenced but not defined")
        } else if defined && (elsewhere || matches!(answer, Emission::NoSymbol(_))) {
            Some("defined")
        } else if matches!(answer, Emission::Always(_)) && !defined {
            Some("not defined")
        } else {
            None
        };
        if let Some(why) = why {
            bad.push(format!("{}: answer {answer:?}, symbol {why} ({states:?})", names[0]));
        }
    }
    bad
}

/// Lower `src` at optimization level `opt` and compare; `Err` names why
/// kiln rejected it.
fn check(src: &str, opt: u8, tally: &mut Tally, verbose: bool) -> Result<Vec<String>, String> {
    let args = args_of(src);
    let arch = if args.iter().any(|a| a.starts_with("--target=x86_64")) {
        Arch::X86_64
    } else {
        Arch::AArch64
    };
    let exceptions = !args.contains(&"-fno-exceptions");
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).map_err(|e| format!("{e:?}"))?;
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let target = Target::for_arch(arch);
    let mut tu = parse_tu(
        &sm,
        &interner,
        file,
        &engine,
        target.clone(),
        &ParseOptions { exceptions, ..ParseOptions::default() },
        ConstexprLimits::default(),
    );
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
    let (m, _) = emit_with_debug(&mut tu.ast, &mut tu.oven, &target, &opts, Some(&sm));
    let m = m.map_err(|e| format!("codegen: {e}"))?;
    Ok(compare(&tu.ast, &m, tally, verbose))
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
                // Deep templates and long expressions recurse (the driver's
                // compile thread has 1 GiB).
                .stack_size(256 << 20)
                .spawn_scoped(s, || {
                    let mut tally = Tally::default();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some((path, src)) = inputs.get(i) else { break };
                        let o1 = ["extern template", "gnu_inline", "always_inline"]
                            .iter()
                            .any(|k| src.contains(k));
                        for opt in if o1 { &[0u8, 1][..] } else { &[0u8][..] } {
                            if verbose {
                                eprintln!("{} -O{opt}:", path.display());
                            }
                            match check(src, *opt, &mut tally, verbose) {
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
                })
                .expect("spawn");
        }
    });
    let failures = failures.into_inner().expect("lock");
    let t = total.into_inner().expect("lock");
    let modules = modules.into_inner();
    eprintln!(
        "emission query: {modules} modules from {} files ({} lowerings skipped); {} entities \
         checked ({} defined, {} referenced undefined, {} vtables), {} unknown",
        inputs.len(),
        skipped.into_inner(),
        t.checked,
        t.defined,
        t.undefined,
        t.vtables,
        t.unknown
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
    }
}
