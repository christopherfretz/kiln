//! Identifier accounting for the written-reference table (spec/ast.md
//! §18.8): every identifier token of the main file that reaches the
//! parser is an entry's range, the own name of a declaration (the first
//! identifier of its §19 `name` span), or in the documented set of
//! identifiers that name nothing a rename edits: keywords and builtin
//! trait keywords, the contextual keywords and alternative tokens,
//! attribute names (`__builtin_has_attribute` operands included), keyword
//! arguments and the arguments of attributes clang does not know, labels (`asm goto` labels included), `asm` symbolic
//! operand names and module names. Macro names, directive text and `#pragma` text never
//! reach the parser (the preprocessor consumes them), so they are not
//! counted. A name the table misses is a name a tooling client's rename
//! does not edit.
//!
//! The default test runs over the `.cpp` files of
//! `tests/conformance/written_refs/` and wants no identifier left over.
//! `KILN_REFS_DIR=<dir> cargo test -p kiln_parse --test
//! written_refs_accounting -- --ignored --nocapture` runs it over every
//! `.cpp` file of a directory tree and prints the leftovers, grouped by
//! the token before them; `KILN_REFS_STRICT=1` makes any leftover fail.
//! A file with an error (an include the test cannot resolve, a
//! diagnosed construct) is skipped: its recovery records what it can.
//!
//! `cargo test -p kiln_parse --test written_refs_accounting --
//! --ignored standard_library --nocapture` (WP-1934) accounts the host's
//! libstdc++ instead: a TU that includes `<bits/stdc++.h>`, configured as
//! the driver configures `-std=c++26`, every identifier of every header
//! the parser sees counted (`KILN_REFS_TU=<source text>` replaces the
//! TU). The default test also runs strictly over a pinned list of
//! `tests/conformance` directories (§18.8).

#[path = "../../kiln_driver/tests/toolchain/mod.rs"]
mod toolchain;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::Std;
use kiln_lex::{Punct, TokKind};
use kiln_parse::keywords::Keywords;
use kiln_parse::parse_preprocessed;
use kiln_parse::{ConstexprLimits, ParseOptions, parse_tu};
use kiln_pp::{
    ClangFeatures, DirGroup, HeaderSearch, IncludeResolver, PpOptions, PredefConfig, Preprocessor,
    RealFs, SearchDirSpec, SearchList, build_predefines,
};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::{Interner, Symbol};
use kiln_source::{FileId, Loc, SourceManager};

/// Where an identifier is, besides ordinary code.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Code,
    /// Inside an attribute (`[[...]]`, `__attribute__((...))`,
    /// `__declspec(...)`, the attribute operand of
    /// `__builtin_has_attribute`), at parenthesis depth `depth` within
    /// its attribute list, in the argument list of attribute `owner` (the
    /// last name at the list's own level), whose first token is spelled
    /// at `owner_at`; `cxx11` in a `[[...]]` list.
    Attr {
        depth: u32,
        owner: Option<Symbol>,
        owner_at: Option<At>,
        cxx11: bool,
    },
    /// Inside the parentheses of an `asm` statement or declaration, at
    /// parenthesis nesting `depth` (1 at the `asm(...)` top level).
    Asm(u32),
    /// After `module` / `import` in a module directive.
    Module,
    /// In a `__label__` declaration (GNU local labels), up to its `;`.
    LocalLabels,
}

/// Where a token is spelled: its file and offset.
type At = (FileId, u32);

/// One identifier token the parser saw, spelled in a counted file.
#[derive(Clone, Copy)]
struct Ident {
    at: At,
    sym: Symbol,
    /// The tokens just before and after it (by stream order).
    prev: Option<TokKind>,
    next: Option<TokKind>,
    place: Place,
}

/// What one file left over.
struct Report {
    /// The identifiers counted.
    seen: usize,
    /// `(line:col, spelling, token before)` of each leftover.
    left: Vec<(String, String, String)>,
    /// The file had errors and was skipped.
    skipped: bool,
}

/// Which files' identifiers are counted.
#[derive(Clone, Copy)]
enum Scope {
    /// The main file.
    Main(FileId),
    /// Every file read from disk: the headers of a TU whose main file
    /// is in memory (the predefines are in memory too).
    Headers,
}

/// `at` as `line:col`, after the file's name for [`Scope::Headers`].
fn line_col(sm: &SourceManager, scope: Scope, (file, off): At) -> String {
    let text = sm.text(file);
    let before = &text[..off as usize];
    let line = before.bytes().filter(|&b| b == b'\n').count() + 1;
    let col = off as usize - before.rfind('\n').map_or(0, |i| i + 1) + 1;
    match scope {
        Scope::Main(_) => format!("{line}:{col}"),
        Scope::Headers => format!("{}:{line}:{col}", sm.file_name(file)),
    }
}

/// Where `l` is spelled, when that is in a counted file.
fn spelled(sm: &SourceManager, scope: Scope, l: Loc) -> Option<At> {
    if !l.is_valid() {
        return None;
    }
    let (f, o) = sm.offset_of(sm.spelling_loc(l))?;
    let counted = match scope {
        Scope::Main(main) => f == main,
        Scope::Headers => !sm.is_virtual(f),
    };
    counted.then_some((f, o))
}

/// An attribute name without its `__x__` spelling's underscores.
fn normalized(interner: &Interner, s: Symbol) -> String {
    let t = interner.as_str(s);
    t.strip_prefix("__").and_then(|t| t.strip_suffix("__")).unwrap_or(t).to_owned()
}

/// The host's search list and predefines for `-std=c++26` with
/// libstdc++, as the driver builds them (`kiln_parse/tests/snap.rs`).
struct Host {
    triple: &'static str,
    dirs: Vec<SearchDirSpec>,
    predefines: String,
}

impl Host {
    /// `None` (the test prints why) on a host without the resource
    /// files or the headers.
    fn new(test: &str) -> Option<Host> {
        let triple = match std::env::consts::ARCH {
            "aarch64" => "aarch64-unknown-linux-gnu",
            "x86_64" => "x86_64-unknown-linux-gnu",
            _ => return None,
        };
        let resource = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../resource");
        let list = toolchain::libstdcxx_search_list(&resource, triple)?;
        let res_inc = resource.join("include").display().to_string();
        let mut dirs = Vec::new();
        for line in list.lines() {
            let (group, p) = if let Some(p) = line.strip_prefix("#   -internal-isystem ") {
                (DirGroup::System, p)
            } else if let Some(p) = line.strip_prefix("#   -internal-externc-isystem ") {
                (DirGroup::ExternCSystem, p)
            } else {
                continue;
            };
            let p =
                if p.ends_with("/lib/clang/19/include") { res_inc.clone() } else { p.to_owned() };
            dirs.push(SearchDirSpec::new(p, group));
        }
        if !dirs.iter().any(|d| Path::new(&d.path).join("bits/stdc++.h").is_file()) {
            toolchain::missing(toolchain::REQUIRE_GCC, test, "no libstdc++ headers on this host");
            return None;
        }
        let base = std::fs::read_to_string(resource.join(format!("predefines/{triple}.c++26.txt")))
            .ok()?;
        let mut cfg = PredefConfig::new(true);
        cfg.gnu = false;
        cfg.aarch64 = triple.starts_with("aarch64");
        cfg.reflection = true;
        cfg.std_float_aliases = true;
        let predefines = build_predefines(&base, &cfg, &[]);
        Some(Host { triple, dirs, predefines })
    }

    fn target(&self) -> Target {
        Target::for_arch(if self.triple.starts_with("x86_64") {
            Arch::X86_64
        } else {
            Arch::AArch64
        })
    }
}

/// The parser options: the default ones, and for `host` the driver's
/// `-std=c++26` with libstdc++.
fn parse_options(host: Option<&Host>) -> ParseOptions {
    let opts = ParseOptions { written_refs: true, decl_extents: true, ..ParseOptions::default() };
    match host {
        None => opts,
        Some(_) => {
            ParseOptions { std: Std::Cxx26, reflection: true, gnu_lib_builtins: true, ..opts }
        }
    }
}

/// [`parse_options`] for the source `src`: with `-freflection` when its
/// `//@ args:` line has it, since `^^` is one token only then (WP-5560).
fn parse_options_of(src: &str, host: Option<&Host>) -> ParseOptions {
    let defaults = parse_options(host);
    let reflection = defaults.reflection
        || src.lines().any(|line| {
            line.strip_prefix("//@ args:")
                .is_some_and(|args| args.split_whitespace().any(|flag| flag == "-freflection"))
        });
    ParseOptions { reflection, ..defaults }
}

/// The predefined macros of `kiln -std=c++26 --target=x86_64-linux-gnu`
/// for `opts`, so `__SIZE_TYPE__` and the others are defined as on the
/// command line (without them a corpus file's `using size_t =
/// __SIZE_TYPE__;` is invalid, which once made the constant evaluator
/// panic, WP-2173).
fn x86_64_predefines(opts: &ParseOptions) -> String {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../resource/predefines/x86_64-unknown-linux-gnu.c++26.txt");
    let base = std::fs::read_to_string(base).expect("the predefines file");
    let mut cfg = PredefConfig::new(true);
    cfg.gnu = opts.gnu;
    cfg.aarch64 = false;
    cfg.reflection = opts.reflection;
    build_predefines(&base, &cfg, &[])
}

/// A preprocessor as `parse_tu` configures one, with predefines (the
/// x86-64 ones, or `host`'s) and `host`'s search list and feature
/// queries; its main file entered.
fn preprocessor<'a, 'd>(
    sm: &'a SourceManager,
    engine: &'d DiagEngine<'a>,
    interner: &'a Interner,
    main: FileId,
    host: Option<&Host>,
) -> Preprocessor<'a, 'd> {
    preprocessor_with_options(sm, engine, interner, main, host, &parse_options(host))
}

fn preprocessor_with_options<'a, 'd>(
    sm: &'a SourceManager,
    engine: &'d DiagEngine<'a>,
    interner: &'a Interner,
    main: FileId,
    host: Option<&Host>,
    opts: &ParseOptions,
) -> Preprocessor<'a, 'd> {
    let mut ppo = PpOptions::new(opts.std);
    ppo.predefines = match host {
        Some(h) => h.predefines.clone(),
        None => x86_64_predefines(opts),
    };
    ppo.char8 = opts.char8;
    ppo.reflection = opts.reflection;
    ppo.parser_pragmas = true;
    ppo.modules = Some(kiln_pp::ModuleOptions::default());
    let mut pp = Preprocessor::new(sm, engine, interner, ppo);
    if let Some(h) = host {
        let mut fs = RealFs::new();
        let list = SearchList::build(&h.dirs, true, &mut fs);
        let r: Box<dyn IncludeResolver> = Box::new(HeaderSearch::new(fs, list));
        pp.set_include_resolver(r);
        let features = ClangFeatures::new(h.triple, Std::Cxx26, &[]).expect("a known triple");
        pp.set_feature_queries(Box::new(features));
    }
    pp.enter_main_file(main);
    pp
}

/// What the `(` after a keyword opens.
#[derive(Clone, Copy)]
enum Opening {
    /// An attribute list at this base depth.
    Attr(u32),
    HasAttribute,
    Asm,
}

/// The nesting state of the identifier scan.
#[derive(Default)]
struct Scan {
    /// Attribute nesting: `[[` opens with its list at depth 0 and closes
    /// at the `]]` that matches; `__attribute__((` has its list at
    /// parenthesis depth 2, `__declspec(` at 1. `(base, depth)`: `base`
    /// 0 for `[[`.
    attr: Option<(u32, u32)>,
    /// What the next `(` opens.
    opening: Option<Opening>,
    owner: Option<Symbol>,
    /// Where the current attribute's first token (its scope or name) is
    /// spelled.
    owner_at: Option<At>,
    /// `__builtin_has_attribute(e, attr...)`: the parenthesis depth inside
    /// it until the `,` after which its attribute list starts (base 1).
    has_attr: Option<u32>,
    /// The parenthesis depth of an `asm` operand list.
    asm: Option<u32>,
    module: bool,
    local_labels: bool,
}

impl Scan {
    /// Tracks punctuator `p` between `prev` and `next`.
    fn punct(&mut self, p: Punct, prev: Option<TokKind>, next: Option<TokKind>) {
        let deeper = |d: Option<u32>| d.map(|d| d + 1);
        let shallower = |d: Option<u32>| d.and_then(|d| (d > 1).then(|| d - 1));
        match p {
            Punct::LSquare
                if self.attr.is_none() && next == Some(TokKind::Punct(Punct::LSquare)) =>
            {
                self.attr = Some((0, 0));
            }
            // `[[=e]]`: the names of an annotation's expression are names.
            Punct::Equal
                if self.attr == Some((0, 0))
                    && matches!(prev, Some(TokKind::Punct(Punct::LSquare | Punct::Comma))) =>
            {
                self.attr = None;
            }
            Punct::RSquare
                if self.attr == Some((0, 0)) && prev == Some(TokKind::Punct(Punct::RSquare)) =>
            {
                self.attr = None;
            }
            Punct::LParen => {
                let opening = self.opening.take();
                self.attr = match (opening, self.attr) {
                    (Some(Opening::Attr(base)), _) => Some((base, 1)),
                    (_, a) => a.map(|(b, d)| (b, d + 1)),
                };
                self.has_attr = match opening {
                    Some(Opening::HasAttribute) => Some(1),
                    _ => deeper(self.has_attr),
                };
                self.asm = match opening {
                    Some(Opening::Asm) => Some(1),
                    _ => deeper(self.asm),
                };
            }
            Punct::RParen => {
                if let Some((b, d)) = self.attr {
                    self.attr = if b > 0 && d <= 1 { None } else { Some((b, d.saturating_sub(1))) };
                }
                self.asm = shallower(self.asm);
                self.has_attr = shallower(self.has_attr);
            }
            Punct::Comma if self.has_attr == Some(1) && self.attr.is_none() => {
                self.has_attr = None;
                self.attr = Some((1, 1));
            }
            Punct::Semi => {
                self.module = false;
                self.local_labels = false;
            }
            _ => {}
        }
    }

    /// Where an identifier `s` spelled at `at`, after `prev`, at the
    /// current point is.
    fn place(&mut self, s: Symbol, at: At, prev: Option<TokKind>) -> Place {
        if let Some((b, d)) = self.attr {
            let depth = d.saturating_sub(b);
            if depth == 0 {
                self.owner = Some(s);
                if prev != Some(TokKind::Punct(Punct::ColonColon)) {
                    self.owner_at = Some(at);
                }
            }
            Place::Attr { depth, owner: self.owner, owner_at: self.owner_at, cxx11: b == 0 }
        } else if let Some(d) = self.asm {
            Place::Asm(d)
        } else if self.module {
            Place::Module
        } else if self.local_labels {
            Place::LocalLabels
        } else {
            Place::Code
        }
    }
}

/// The identifier tokens of the counted files the parser sees: the
/// preprocessed stream, as the parse builds it.
fn idents(
    sm: &SourceManager,
    interner: &Interner,
    main: FileId,
    scope: Scope,
    host: Option<&Host>,
    opts: &ParseOptions,
) -> Vec<Ident> {
    let engine = DiagEngine::new(sm, &DiagOptions::default(), MemorySink::new());
    let mut pp = preprocessor_with_options(sm, &engine, interner, main, host, opts);
    // `__attribute` is GCC's other spelling of `__attribute__`.
    let attributes = [interner.intern("__attribute__"), interner.intern("__attribute")];
    let declspec = interner.intern("__declspec");
    let has_attribute = interner.intern("__builtin_has_attribute");
    let local_label = interner.intern("__label__");
    let asms: Vec<Symbol> =
        ["asm", "__asm", "__asm__"].iter().map(|s| interner.intern(s)).collect();
    let module = interner.intern("module");
    let import = interner.intern("import");
    let mut toks = Vec::new();
    loop {
        let t = pp.next();
        if t.is_eof() {
            break;
        }
        toks.push(t);
    }
    let mut out = Vec::new();
    let mut scan = Scan::default();
    for (i, t) in toks.iter().enumerate() {
        let prev = i.checked_sub(1).map(|j| toks[j].kind);
        let next = toks.get(i + 1).map(|n| n.kind);
        let s = match t.kind {
            TokKind::Punct(p) => {
                scan.punct(p, prev, next);
                continue;
            }
            TokKind::Identifier(s) => s,
            _ => continue,
        };
        if scan.attr.is_none() && (attributes.contains(&s) || s == declspec) {
            scan.opening = Some(Opening::Attr(if s == declspec { 1 } else { 2 }));
            continue;
        }
        if scan.attr.is_none() && scan.has_attr.is_none() && s == has_attribute {
            scan.opening = Some(Opening::HasAttribute);
            continue;
        }
        if s == local_label {
            scan.local_labels = true;
            continue;
        }
        if scan.asm.is_none() && asms.contains(&s) {
            scan.opening = Some(Opening::Asm);
            continue;
        }
        let starts_directive = (s == module || s == import)
            && matches!(next, Some(TokKind::Identifier(_) | TokKind::Punct(_)))
            && prev.is_none_or(|p| {
                matches!(p, TokKind::Punct(Punct::Semi | Punct::RBrace | Punct::LBrace))
                    || matches!(p, TokKind::Identifier(_))
            });
        let Some(at) = spelled(sm, scope, t.span.lo) else { continue };
        let place = scan.place(s, at, prev);
        out.push(Ident { at, sym: s, prev, next, place });
        scan.module |= starts_directive;
    }
    out
}

/// The identifier offsets covered by entries and declaration names.
fn covered(
    sm: &SourceManager,
    scope: Scope,
    tu: &kiln_parse::ParsedTu,
    ids: &[Ident],
) -> HashSet<At> {
    let mut sorted: Vec<(At, bool)> = ids
        .iter()
        .map(|i| (i.at, matches!(i.prev, Some(TokKind::StringLit(_) | TokKind::RawStringLit(_)))))
        .collect();
    sorted.sort_unstable_by_key(|&(at, _)| at);
    sorted.dedup_by_key(|&mut (at, _)| at);
    let mut cov = HashSet::new();
    let mut span = |lo: Loc, hi: Loc, first_only: bool, literal_op_suffix: bool| {
        let Some(a) = spelled(sm, scope, lo) else { return };
        let b =
            spelled(sm, scope, hi).filter(|&b| b.0 == a.0 && b.1 > a.1).unwrap_or((a.0, a.1 + 1));
        let start = sorted.partition_point(|&(o, _)| o < a);
        let mut seen_first = false;
        for &(o, after_string) in &sorted[start..] {
            if o >= b {
                break;
            }
            if !seen_first {
                cov.insert(o);
                seen_first = true;
                if first_only && !literal_op_suffix {
                    break;
                }
            } else if literal_op_suffix {
                // A spaced `literal-operator-id` (`operator"" _y`) has the
                // keyword `operator` first and its own suffix identifier
                // right after the string literal (before any `<args>`).
                if after_string {
                    cov.insert(o);
                }
                break;
            } else {
                cov.insert(o);
            }
        }
    };
    for (_, r) in tu.ast.written_refs.iter() {
        span(r.range.lo, r.range.hi, false, false);
    }
    for (d, e) in tu.ast.decl_extents.iter() {
        if e.name.lo.is_valid() {
            let literal_op =
                tu.ast.decls.get(d).name().kind() == kiln_ast::names::DeclNameKind::LiteralOperator;
            span(e.name.lo, e.name.hi, true, literal_op);
        }
    }
    cov
}

/// The spelling locations of `LabelStmt` definitions (`l:`) in the AST.
fn label_def_locs(sm: &SourceManager, scope: Scope, tu: &kiln_parse::ParsedTu) -> HashSet<At> {
    let mut out = HashSet::new();
    for raw in 1..=tu.ast.stmts.len() as u32 {
        let s = tu.ast.stmts.get(kiln_ast::StmtId::new(raw));
        if s.kind() == kiln_ast::stmt::StmtKind::LabelStmt
            && let Some(at) = spelled(sm, scope, s.loc())
        {
            out.insert(at);
        }
    }
    out
}

fn account(name: &str, src: &str) -> Report {
    account_tu(name, src, None)
}

/// Accounts the TU of main file `src` (named `name`): its main file,
/// or with `host` the headers it includes.
fn account_tu(name: &str, src: &str, host: Option<&Host>) -> Report {
    let sm = SourceManager::new();
    let main = sm.add_virtual(name, src.to_owned()).expect("location space");
    let scope = if host.is_some() { Scope::Headers } else { Scope::Main(main) };
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = parse_options_of(src, host);
    // Not `parse_tu`: it preprocesses with no predefined macros, and the
    // test's preprocessor has the target's, as the command line.
    let pp = preprocessor_with_options(&sm, &engine, &interner, main, host, &opts);
    let target = host.map_or_else(|| Target::for_arch(Arch::X86_64), Host::target);
    let limits = ConstexprLimits::default();
    let (tu, _) = parse_preprocessed(pp, Arc::clone(&interner), &engine, target, &opts, limits);
    if engine.error_count() > 0 {
        if host.is_some() {
            for d in sink.diagnostics().iter().filter(|d| d.level >= kiln_diag::Level::Error) {
                let at = sm.offset_of(d.span.lo).map(|a| line_col(&sm, scope, a));
                eprintln!("{}: {}", at.unwrap_or_default(), d.message);
            }
        }
        return Report { seen: 0, left: Vec::new(), skipped: true };
    }
    let ids = idents(&sm, &interner, main, scope, host, &opts);
    let unknown = unknown_attributes(&sink, &sm, scope);
    let cov = covered(&sm, scope, &tu, &ids);
    let label_defs = label_def_locs(&sm, scope, &tu);
    let kw = Keywords::with_std(&interner, opts.gnu, true, true, opts.clang_compat);
    // The contextual keywords, and the alternative tokens ([lex.digraph]),
    // which the parser reads as operators.
    let contextual: HashSet<Symbol> = [
        "final", "override", "pre", "post", "import", "module", "and", "and_eq", "bitand", "bitor",
        "compl", "not", "not_eq", "or", "or_eq", "xor", "xor_eq",
    ]
    .iter()
    .map(|s| interner.intern(s))
    .collect();
    let keyword_args = [
        "enum_extensibility",
        "format",
        "mode",
        "visibility",
        "type_visibility",
        "pcs",
        "zero_call_used_regs",
        "function_return",
        "cpu_dispatch",
        "cpu_specific",
        // `access(read_only, 1)`: the access mode (GCC).
        "access",
        // A builtin's name: a builtin alias names no declaration.
        "__clang_arm_builtin_alias",
        "clang_builtin_alias",
        "builtin_alias",
    ];
    let mut left = Vec::new();
    let mut seen_offs = HashSet::new();
    for i in &ids {
        if !seen_offs.insert(i.at) || cov.contains(&i.at) {
            continue;
        }
        if kw.get(i.sym).is_some() || kw.builtin(i.sym).is_some() || contextual.contains(&i.sym) {
            continue;
        }
        // An attribute name: at the attribute list's own level, or a
        // scoped name's namespace.
        let attr = match i.place {
            Place::Attr { depth, owner, .. } => Some((depth, owner)),
            _ => None,
        };
        if attr.is_some_and(|(d, _)| d == 0 || i.next == Some(TokKind::Punct(Punct::ColonColon))) {
            continue;
        }
        // An attribute's keyword argument: an identifier argument the
        // attribute reads as one of its own words (clang
        // `attributeHasIdentifierArg` and `VariadicIdentifierArgument`:
        // `mode(byte)`, `format(printf, 1, 2)`, `cpu_dispatch(atom)`).
        let lone = matches!(i.prev, Some(TokKind::Punct(Punct::LParen | Punct::Comma)))
            && matches!(i.next, Some(TokKind::Punct(Punct::RParen | Punct::Comma)));
        if let Some((1, Some(o))) = attr
            && lone
            && keyword_args.contains(&normalized(&interner, o).as_str())
        {
            continue;
        }
        if unknown_attribute_argument(i, &unknown, lone) {
            continue;
        }
        // Label declarations (a `LabelStmt` definition `l:`, located from
        // the AST rather than any identifier followed by `:`, WP-3699; the
        // names of `__label__ a, b;`), `asm` symbolic operand names
        // (`[name]` at top level of `asm(...)`), and module names. Label
        // uses (`goto l`, `&&l`, `asm goto` label operands) are recorded in
        // `written_refs` (WP-3688) and must be covered above.
        let label_decl = label_defs.contains(&i.at) || i.place == Place::LocalLabels;
        let asm_sym = i.place == Place::Asm(1)
            && i.prev == Some(TokKind::Punct(Punct::LSquare))
            && i.next == Some(TokKind::Punct(Punct::RSquare));
        if label_decl || asm_sym || i.place == Place::Module {
            continue;
        }
        let spelling = interner.as_str(i.sym).to_owned();
        let before = match i.prev {
            Some(TokKind::Identifier(s)) => interner.as_str(s).to_owned(),
            Some(TokKind::Punct(p)) => p.as_str().to_owned(),
            Some(k) => format!("{k:?}"),
            None => "(start)".to_owned(),
        };
        let before =
            if attr.is_some() { format!("attribute argument after {before}") } else { before };
        left.push((line_col(&sm, scope, i.at), spelling, before));
    }
    Report { seen: seen_offs.len(), left, skipped: false }
}

/// The attributes clang does not know, by their first token: the
/// `unknown attribute ignored` warnings of the parse.
fn unknown_attributes(sink: &MemorySink, sm: &SourceManager, scope: Scope) -> HashSet<At> {
    sink.diagnostics()
        .iter()
        .filter(|d| d.id == Some(kiln_diag::DiagId::parse_unknown_attribute))
        .filter_map(|d| spelled(sm, scope, d.span.lo))
        .collect()
}

/// Whether `i` is an argument of an attribute clang does not know (WP-2290):
/// clang skips an unknown `[[...]]` attribute's tokens, and takes a lone
/// identifier first argument of an unknown GNU attribute as an identifier
/// argument (`ParseAttributeArgsCommon`), looking nothing up.
fn unknown_attribute_argument(i: &Ident, unknown: &HashSet<At>, lone: bool) -> bool {
    matches!(i.place, Place::Attr { depth, owner_at: Some(o), cxx11, .. }
        if depth >= 1
            && unknown.contains(&o)
            && (cxx11 || (depth == 1 && i.prev == Some(TokKind::Punct(Punct::LParen)) && lone)))
}

fn cpp_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).expect("a directory").flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p);
            } else if p.extension().is_some_and(|x| x == "cpp") {
                files.push(p);
            }
        }
    }
    files.sort();
    files
}

/// One leftover: `(file, line:col, spelling, token before)`.
type Leftover = (String, String, String, String);

/// Accounts every file on a thread with a large stack (a debug build's
/// frames are large); a front-end panic is reported, not fatal.
/// `(files accounted, files skipped, identifiers, leftovers)`.
fn run(dir: &Path) -> (usize, usize, usize, Vec<Leftover>) {
    let files = cpp_files(dir);
    let base = dir.to_path_buf();
    let worker = std::thread::Builder::new().stack_size(1 << 30).spawn(move || {
        let (mut counted, mut skipped, mut seen) = (0, 0, 0);
        let mut left = Vec::new();
        for f in &files {
            let Ok(src) = std::fs::read_to_string(f) else { continue };
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let shown = f.strip_prefix(&base).unwrap_or(f).display().to_string();
            let Ok(r) = std::panic::catch_unwind(|| account(&name, &src)) else {
                left.push((shown, String::new(), String::new(), "panic".into()));
                continue;
            };
            if r.skipped {
                skipped += 1;
                continue;
            }
            counted += 1;
            seen += r.seen;
            for (at, s, before) in r.left {
                left.push((shown.clone(), at, s, before));
            }
        }
        (counted, skipped, seen, left)
    });
    worker.expect("a thread").join().expect("no panic")
}

/// Prints `left` grouped by the token before each leftover, the largest
/// group first (all of a group with `KILN_REFS_ALL`, else 8).
fn print_groups(left: &[Leftover]) {
    let mut by_before: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (f, at, s, b) in left {
        let f = if f.is_empty() { String::new() } else { format!("{f}:") };
        by_before.entry(b.as_str()).or_default().push(format!("{f}{at}: '{s}'"));
    }
    let mut groups: Vec<_> = by_before.into_iter().collect();
    groups.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
    let all = std::env::var_os("KILN_REFS_ALL").is_some();
    for (b, v) in &groups {
        eprintln!("== after {b}: {}", v.len());
        for x in v.iter().take(if all { usize::MAX } else { 8 }) {
            eprintln!("  {x}");
        }
    }
}

fn conformance() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance")
}

/// The `tests/conformance` directories the default test also accounts
/// strictly (§18.8): declarations, classes, templates, overloading,
/// lookup and expressions, every identifier accounted for over all of
/// their files without errors, in a few seconds.
const PINNED: &[&str] = &[
    "basic.lookup.argdep",
    "class.derived",
    "class.friend",
    "class.mem",
    "class.virtual",
    "dcl.init.list",
    "expr.prim.lambda.capture",
    "namespace.udecl",
    "over.match.class.deduct",
    "temp.dep.type",
    "temp.expl.spec",
    "temp.friend",
    "temp.inst",
    "temp.names",
    "temp.variadic",
    "templates",
];

/// The `tests/conformance` directories of the reflection and splice
/// syntax, accounted for as the [`PINNED`] ones (WP-5560).
const REFLECTION: &[&str] =
    &["expr.reflect", "basic.splice", "dcl.type.splice", "expr.prim.splice"];

/// Every identifier of the written-reference corpus, and of the pinned
/// and the reflection directories, is accounted for.
#[test]
fn every_identifier_is_accounted_for() {
    let dir = conformance().join("written_refs");
    let (counted, _skipped, seen, mut left) = run(&dir);
    assert!(counted >= 20, "the corpus parses ({counted} files)");
    assert!(seen > 1000, "the corpus has identifiers ({seen})");
    let (mut pinned_counted, mut pinned_seen) = (0, 0);
    for d in PINNED.iter().chain(REFLECTION) {
        let (c, _, s, l) = run(&conformance().join(d));
        assert!(c > 0, "{d}: no file without errors");
        pinned_counted += c;
        pinned_seen += s;
        left.extend(l.into_iter().map(|(f, at, s, b)| (format!("{d}/{f}"), at, s, b)));
    }
    eprintln!("pinned: {pinned_counted} files, {pinned_seen} identifiers");
    assert!(pinned_counted >= 500, "the pinned directories parse ({pinned_counted} files)");
    assert!(pinned_seen > 40_000, "the pinned directories have identifiers ({pinned_seen})");
    let lines: Vec<String> =
        left.iter().map(|(f, at, s, b)| format!("{f}:{at}: '{s}' (after {b})")).collect();
    assert!(lines.is_empty(), "{} identifiers left over:\n{}", lines.len(), lines.join("\n"));
}

/// WP-2173: two corpus files whose enumeration's underlying type is an
/// alias of an invalid type ([dcl.typedef]/2, [dcl.enum]/2) made the
/// constant evaluator panic: `type-aware-direct-call.cpp` only without the
/// target's predefined macros (its `using size_t = __SIZE_TYPE__;`), as
/// `parse_tu` preprocesses. Both are diagnosed, not a panic, with and
/// without them.
#[test]
fn invalid_alias_enum_bases_are_diagnosed() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance");
    let worker = std::thread::Builder::new().stack_size(1 << 30).spawn(move || {
        for (f, bare) in [
            ("expr.const/type-aware-direct-call.cpp", 12),
            ("dcl.enum/invalid-alias-base-constexpr-ice.cpp", 3),
        ] {
            let src = std::fs::read_to_string(dir.join(f)).expect("the corpus file");
            assert!(account(f, &src).skipped, "{f}: diagnosed with the predefined macros");
            let sm = SourceManager::new();
            let main = sm.add_virtual(f, src).expect("location space");
            let interner = Arc::new(Interner::new());
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let opts = ParseOptions::default();
            let target = Target::for_arch(Arch::X86_64);
            let limits = ConstexprLimits::default();
            let _ = parse_tu(&sm, &interner, main, &engine, target, &opts, limits);
            assert_eq!(engine.error_count(), bare, "{f}: diagnosed without them");
        }
    });
    worker.expect("a thread").join().expect("no panic");
}

/// The same accounting over the `.cpp` files of `KILN_REFS_DIR`.
#[test]
#[ignore = "set KILN_REFS_DIR to a directory of sources"]
fn every_identifier_is_accounted_for_in_a_directory() {
    let Ok(dir) = std::env::var("KILN_REFS_DIR") else { return };
    let (counted, skipped, seen, left) = run(Path::new(&dir));
    eprintln!(
        "{counted} files accounted ({skipped} skipped with errors), {seen} identifiers, {} left over",
        left.len()
    );
    print_groups(&left);
    if std::env::var_os("KILN_REFS_STRICT").is_some() {
        assert!(left.is_empty(), "{} identifiers left over", left.len());
    }
}

/// The same accounting over the host's libstdc++: every identifier of
/// every header a TU that includes `<bits/stdc++.h>` reads (WP-1934).
#[test]
#[ignore = "parses <bits/stdc++.h> in-process (about a minute in a debug build)"]
fn every_identifier_is_accounted_for_in_the_standard_library() {
    let Some(host) = Host::new("every_identifier_is_accounted_for_in_the_standard_library") else {
        return;
    };
    let src = std::env::var("KILN_REFS_TU").unwrap_or_else(|_| "#include <bits/stdc++.h>\n".into());
    let worker = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || account_tu("stdcxx.cpp", &src, Some(&host)));
    let r = worker.expect("a thread").join().expect("no panic");
    assert!(!r.skipped, "the TU has errors");
    let left: Vec<Leftover> =
        r.left.into_iter().map(|(at, s, b)| (String::new(), at, s, b)).collect();
    eprintln!("{} identifiers, {} left over", r.seen, left.len());
    print_groups(&left);
    if std::env::var_os("KILN_REFS_STRICT").is_some() {
        assert!(left.is_empty(), "{} identifiers left over", left.len());
    }
}

// ---------------------------------------------------------------------
// The join (spec/ast.md §18.11.1, WP-2326): a name expression and its entry
// ---------------------------------------------------------------------

/// The name expressions of `src` (named `name`) without an entry they
/// join: every `DeclRefExpr` and `MemberExpr` of the code as written
/// (`kiln_ast::dump::for_each_written_expr`) whose declaration has a name
/// must have exactly one entry whose `name_lo` is the expression's
/// `loc()`, of role `expr`, `member`, `template` or `concept`, with the
/// expression's declaration as its entity; a user-defined literal's
/// literal operator joins its `ud-suffix` entry instead (§18.13.4). With
/// it, the operator join (§18.13.7): every resolved operator call at a
/// token spelling its operator (or within a rewritten comparison) has an
/// `operator` entry at that token naming its function. `None`: the file
/// has errors. Each mismatch is `(line:col, what)`.
fn join(name: &str, src: &str) -> Option<JoinReport> {
    use kiln_ast::written_refs::RefRole;
    let sm = SourceManager::new();
    let main = sm.add_virtual(name, src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = parse_options_of(src, None);
    let pp = preprocessor_with_options(&sm, &engine, &interner, main, None, &opts);
    let target = Target::for_arch(Arch::X86_64);
    let limits = ConstexprLimits::default();
    let (tu, _) = parse_preprocessed(pp, Arc::clone(&interner), &engine, target, &opts, limits);
    if engine.error_count() > 0 {
        return None;
    }
    let ast = &tu.ast;
    let mut at: std::collections::HashMap<Loc, Vec<kiln_ast::written_refs::WrittenRefId>> =
        std::collections::HashMap::new();
    for (id, _) in ast.written_refs.iter() {
        at.entry(ast.written_refs.name_lo(id)).or_default().push(id);
    }
    let walk = written_exprs(ast, &sm, main);
    let (names, opers, rewritten, parent) = (walk.names, walk.opers, walk.rewritten, walk.parent);
    let allocs = walk.allocs;
    let name_of = |d| {
        let mut s = String::new();
        kiln_ast::types::TypeNames::write_decl_name(ast, d, true, &mut s);
        s
    };
    let mut bad = Vec::new();
    let mut checked = 0;
    for e in names {
        let n = ast.exprs.get(e);
        let d = ast.exprs.decl(e);
        let loc = n.loc();
        let Some(a) = spelled(&sm, Scope::Main(main), loc) else { continue };
        let udl = user_parent(ast, &parent, e)
            .is_some_and(|(c, p)| ast.is_udl_call(p) && ast.exprs.callee(p) == c);
        if !udl && implicit_name(ast, &parent, e, src, a.1) {
            continue;
        }
        // `[: r :]` names what `r` reflects and writes no name for it.
        if splice_at(src, a.1) {
            continue;
        }
        checked += 1;
        let ids = at.get(&loc).map_or(&[][..], Vec::as_slice);
        let ok: Vec<_> = ids
            .iter()
            .map(|&id| ast.written_refs.get(id))
            .filter(|r| {
                if udl {
                    return r.role == RefRole::UdSuffix;
                }
                matches!(
                    r.role,
                    RefRole::Expr | RefRole::Member | RefRole::Template | RefRole::Concept
                )
            })
            .collect();
        // A member access in a template pattern that names an overload
        // set has the set's first member as its declaration and an entry
        // naming nothing yet: the set is resolved per specialization
        // (§18.11.1, §18.9.4).
        let overload = n.ty() == kiln_ast::QualType::OVERLOAD;
        let what = match ok.as_slice() {
            [r] if r.entity == Some(d) => continue,
            [r] if overload
                && r.entity.is_none()
                && r.flags & kiln_ast::written_refs::REF_DEPENDENT != 0 =>
            {
                continue;
            }
            [r] => format!(
                "{k:?} of {:?} '{}', entry {} names {:?}",
                ast.decls.get(d).kind(),
                name_of(d),
                r.role.spelling(),
                r.entity.map(|x| ast.decls.get(x).kind()),
                k = n.kind(),
            ),
            [] => format!(
                "{:?} of {:?} '{}': no entry ({} of other roles)",
                n.kind(),
                ast.decls.get(d).kind(),
                name_of(d),
                ids.len()
            ),
            _ => format!("{:?}: {} entries", n.kind(), ok.len()),
        };
        bad.push((line_col(&sm, Scope::Main(main), a), what));
    }
    let (mut opers, mut oper_bad) = join_operators(ast, &sm, main, src, &at, &rewritten, &opers);
    let (n, b) = join_allocs(ast, &sm, main, &allocs);
    opers += n;
    oper_bad.extend(b);
    let (reflects, reflect_bad) = join_reflects(ast, &sm, main, src);
    Some(JoinReport { names: checked, bad, opers, oper_bad, reflects, reflect_bad })
}

/// The expressions of the code as written that [`join`] checks.
struct WrittenExprs {
    /// `DeclRefExpr`s and `MemberExpr`s.
    names: Vec<kiln_ast::ExprId>,
    /// `CXXOperatorCallExpr`s.
    opers: Vec<kiln_ast::ExprId>,
    /// `CXXNewExpr`s and `CXXDeleteExpr`s.
    allocs: Vec<kiln_ast::ExprId>,
    /// The locations of the rewritten comparisons.
    rewritten: HashSet<Loc>,
    /// Each expression's parent as written.
    parent: std::collections::HashMap<kiln_ast::ExprId, kiln_ast::ExprId>,
}

/// Walks the code as written (`kiln_ast::dump::for_each_written_expr`).
fn written_exprs(ast: &kiln_ast::Ast, sm: &SourceManager, main: FileId) -> WrittenExprs {
    use kiln_ast::expr::ExprKind;
    let dopts = kiln_ast::dump::DumpOptions {
        sources: Some(sm),
        main_file: Some(main),
        ..Default::default()
    };
    let mut found = WrittenExprs {
        names: Vec::new(),
        opers: Vec::new(),
        allocs: Vec::new(),
        rewritten: HashSet::new(),
        parent: std::collections::HashMap::new(),
    };
    kiln_ast::dump::for_each_written_expr(ast, &dopts, |e, up| {
        if let Some(p) = up {
            found.parent.entry(e).or_insert(p);
        }
        match ast.exprs.get(e).kind() {
            ExprKind::DeclRefExpr | ExprKind::MemberExpr => found.names.push(e),
            ExprKind::CXXOperatorCallExpr => found.opers.push(e),
            ExprKind::CXXNewExpr | ExprKind::CXXDeleteExpr => found.allocs.push(e),
            ExprKind::CXXRewrittenBinaryOperator => {
                found.rewritten.insert(ast.exprs.get(e).loc());
            }
            _ => {}
        }
    });
    for v in [&mut found.names, &mut found.opers, &mut found.allocs] {
        v.sort_unstable();
        v.dedup();
    }
    found
}

/// The operator half of [`join`] (§18.13.7): each resolved operator call
/// in `opers` at a token spelling its operator (or within a rewritten
/// comparison, `rewritten`) has an `operator` entry at that token naming
/// its function. The number checked and the mismatches.
fn join_operators(
    ast: &kiln_ast::Ast,
    sm: &SourceManager,
    main: FileId,
    src: &str,
    at: &std::collections::HashMap<Loc, Vec<kiln_ast::written_refs::WrittenRefId>>,
    rewritten: &HashSet<Loc>,
    opers: &[kiln_ast::ExprId],
) -> (usize, Vec<(String, String)>) {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::names::OverloadedOperator as OO;
    use kiln_ast::written_refs::RefRole;
    let name_of = |d| {
        let mut s = String::new();
        kiln_ast::types::TypeNames::write_decl_name(ast, d, true, &mut s);
        s
    };
    let (mut oper_checked, mut oper_bad) = (0, Vec::new());
    for &e in opers {
        let n = ast.exprs.get(e);
        let loc = n.loc();
        if n.is_type_dependent() {
            continue;
        }
        let Some(a) = spelled(sm, Scope::Main(main), loc) else { continue };
        let mut callee = ast.exprs.callee(e);
        while ast.exprs.get(callee).kind() == ExprKind::ImplicitCastExpr {
            callee = ast.exprs.operand(callee);
        }
        if ast.exprs.get(callee).kind() != ExprKind::DeclRefExpr {
            continue;
        }
        let d = ast.exprs.decl(callee);
        // A call with no token of its own (a range-for's, a defaulted
        // comparison's, the comma operator of a cast's parenthesized
        // operand, built at the `(`) is the exception (§18.13.7).
        let op = ast.exprs.operator_call_op(e);
        let text = src.get(a.1 as usize..).unwrap_or("");
        let sp = op.spelling();
        let spelled_here = match op {
            OO::Subscript | OO::Call => text.starts_with(&sp[..1]),
            _ => text.starts_with(sp),
        };
        if !spelled_here && !rewritten.contains(&loc) {
            continue;
        }
        oper_checked += 1;
        let ids = at.get(&loc).map_or(&[][..], Vec::as_slice);
        let hit = ids
            .iter()
            .map(|&id| ast.written_refs.get(id))
            .any(|r| r.role == RefRole::Operator && r.entity == Some(d));
        if !hit {
            let what = format!(
                "operator call {:?} to '{}': no operator entry ({} entries there)",
                op,
                name_of(d),
                ids.len()
            );
            oper_bad.push((line_col(sm, Scope::Main(main), a), what));
        }
    }
    (oper_checked, oper_bad)
}

/// The new- and delete-expression half of the operator join (spec/ast.md
/// §18.13.6, stage 6c): each one of `allocs` that selected an allocation
/// or deallocation function has an `operator` entry naming it whose
/// qualified name begins at the expression's location (its `::`, else
/// its keyword). The deallocation function of a new-expression (called
/// if the initialization throws) has no entry and is not checked.
fn join_allocs(
    ast: &kiln_ast::Ast,
    sm: &SourceManager,
    main: FileId,
    allocs: &[kiln_ast::ExprId],
) -> (usize, Vec<(String, String)>) {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::written_refs::RefRole;
    let refs = &ast.written_refs;
    let mut at: std::collections::HashMap<Loc, Vec<kiln_ast::written_refs::WrittenRefId>> =
        std::collections::HashMap::new();
    for (id, r) in refs.iter() {
        if r.role == RefRole::Operator {
            at.entry(refs.qualified_lo(id)).or_default().push(id);
        }
    }
    let (mut checked, mut bad) = (0, Vec::new());
    for &e in allocs {
        let n = ast.exprs.get(e);
        let f = match n.kind() {
            ExprKind::CXXNewExpr => ast.exprs.new_extra(e).operator_new,
            _ => ast.exprs.operator_delete(e),
        };
        let Some(f) = f else { continue };
        let Some(a) = spelled(sm, Scope::Main(main), n.loc()) else { continue };
        checked += 1;
        let ids = at.get(&n.loc()).map_or(&[][..], Vec::as_slice);
        if !ids.iter().any(|&id| refs.get(id).entity == Some(f)) {
            let what = format!("{:?}: no operator entry naming its function", n.kind());
            bad.push((line_col(sm, Scope::Main(main), a), what));
        }
    }
    (checked, bad)
}

/// What [`join`] checked of one file: name expressions and operator
/// calls, with their mismatches as `(line:col, what)`.
struct JoinReport {
    names: usize,
    bad: Vec<(String, String)>,
    opers: usize,
    oper_bad: Vec<(String, String)>,
    reflects: usize,
    reflect_bad: Vec<(String, String)>,
}

/// Which half of [`join`]'s report [`run_join`] gives.
#[derive(Clone, Copy)]
enum JoinHalf {
    Names,
    Operators,
    Reflections,
}

/// Whether a splice-specifier begins at offset `at` of `src`.
fn splice_at(src: &str, at: u32) -> bool {
    let s = &src[at as usize..];
    let s = s.strip_prefix("template").or_else(|| s.strip_prefix("typename")).unwrap_or(s);
    s.trim_start().starts_with("[:")
}

/// What the expressions of each written `^^` reflect (`None`: a dependent
/// name), by the offset of the `^^`.
type Hats = BTreeMap<u32, Vec<Option<kiln_ast::DeclId>>>;

/// The written `^^` of `src`, and the lines where a macro writes one (its
/// operand is not looked for). `offset` gives a location's place in `src`.
fn written_hats(
    ast: &kiln_ast::Ast,
    src: &str,
    offset: &dyn Fn(Loc) -> Option<u32>,
) -> (Hats, HashSet<usize>) {
    use kiln_ast::expr::ExprKind;
    use kiln_ast::reflect::Reflectee;
    let mut hats = Hats::new();
    let mut macro_lines = HashSet::new();
    for e in (1..=ast.exprs.len() as u32).map(kiln_ast::ExprId::new) {
        let x = ast.exprs.get(e);
        if x.kind() != ExprKind::CXXReflectExpr {
            continue;
        }
        let Some(at) = offset(x.loc()) else { continue };
        if x.loc().is_macro() {
            macro_lines.insert(line_of(src, at));
            continue;
        }
        // The value of a template argument, at the parameter's use.
        if !src[at as usize..].starts_with("^^") {
            continue;
        }
        let of = hats.entry(at).or_default();
        if ast.exprs.reflect_dependent_name(e).is_some() {
            of.push(None);
            continue;
        }
        match ast.reflect_operand(e) {
            Reflectee::Decl(d) | Reflectee::NamespaceAlias(d) => of.push(Some(d)),
            Reflectee::Namespace(d) if d != ast.tu => of.push(Some(d)),
            Reflectee::Template(t) => of.extend(ast.types.template_decl(t).map(Some)),
            _ => {}
        }
    }
    (hats, macro_lines)
}

/// The line (from 0) of offset `at` of `src`.
fn line_of(src: &str, at: u32) -> usize {
    src[..at as usize].matches('\n').count()
}

/// The reflection half of [`join`] (§18.4.1, WP-5560): each written `^^`
/// that reflects a named declaration, or a dependent name, has exactly one
/// entry marked as its operand's name, which is at the operand and names
/// that declaration; every marked entry is the operand of a written `^^`.
/// An operand is found from its entry: the token before the first of its
/// qualifier is the `^^` (a type-id can have other specifiers first, so a
/// type has only the second half). Every `CXXReflectExpr` of the file is
/// read, whether or not a written-expression walk reaches it (the operand
/// of a splice, a template argument), with the ones instantiation makes at
/// the same `^^`. The number checked and the mismatches.
fn join_reflects(
    ast: &kiln_ast::Ast,
    sm: &SourceManager,
    main: FileId,
    src: &str,
) -> (usize, Vec<(String, String)>) {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{QualLink, REF_DEPENDENT, RefRole, WrittenRefId};
    let refs = &ast.written_refs;
    let offset = |l| match sm.offset_of(sm.expansion_loc(l)) {
        Some((f, o)) if f == main => Some(o),
        _ => None,
    };
    let (hats, macro_lines) = written_hats(ast, src, &offset);
    // The `^^` before each marked entry.
    let mut marked: BTreeMap<u32, Vec<WrittenRefId>> = BTreeMap::new();
    let mut bad = Vec::new();
    for &id in refs.reflect_operands() {
        let mut first = id;
        let lo = loop {
            match refs.get(first).qualifier.link() {
                QualLink::Entry(q) => first = q,
                QualLink::Global => break refs.global_colon(first),
                QualLink::Specifier => break refs.specifier_lo(first),
                QualLink::None => break Some(refs.get(first).range.lo),
            }
        };
        let Some(lo) = lo.and_then(offset) else { continue };
        let before = src[..lo as usize].trim_end();
        let before = before.strip_suffix("template").unwrap_or(before).trim_end();
        let before = before.strip_suffix('~').unwrap_or(before).trim_end();
        if before.ends_with("^^") {
            marked.entry(before.len() as u32 - 2).or_default().push(id);
        } else if !macro_lines.contains(&line_of(src, lo))
            && !matches!(refs.get(id).role, RefRole::Type | RefRole::Template)
        {
            let at = line_col(sm, Scope::Main(main), (main, lo));
            bad.push((at, "a marked entry after no `^^`".to_owned()));
        }
    }
    // The entity of an entry, a member of an anonymous union as its field.
    let same = |x: kiln_ast::DeclId, d: kiln_ast::DeclId| {
        let x = ast.strip_shadow(x);
        ast.first(ast.indirect_field_leaf(x).unwrap_or(x)) == ast.first(d)
    };
    let mut checked = 0;
    for (&at, of) in &hats {
        if of.is_empty() {
            continue;
        }
        checked += 1;
        let ids = marked.get(&at).map_or(&[][..], Vec::as_slice);
        let what = match ids {
            [id] => {
                let r = refs.get(*id);
                let named = match r.entity {
                    None => r.flags & REF_DEPENDENT != 0 && of.contains(&None),
                    // `^^vt<T>` names the template.
                    Some(x) => {
                        of.iter().flatten().any(|&d| same(x, d))
                            || (of.contains(&None)
                                && matches!(
                                    ast.decls.get(x).kind(),
                                    DeclKind::VarTemplate | DeclKind::FunctionTemplate
                                ))
                    }
                };
                if named {
                    continue;
                }
                let kind = |d: kiln_ast::DeclId| ast.decls.get(d).kind();
                format!(
                    "`^^` of {:?}: the entry names {:?}",
                    of.iter().map(|d| d.map(kind)).collect::<Vec<_>>(),
                    r.entity.map(kind),
                )
            }
            _ => format!("`^^`: {} entries", ids.len()),
        };
        bad.push((line_col(sm, Scope::Main(main), (main, at)), what));
    }
    for at in marked.keys().filter(|at| !hats.contains_key(at)) {
        let at = line_col(sm, Scope::Main(main), (main, *at));
        bad.push((at, "a marked entry of no written `^^`".to_owned()));
    }
    (checked, bad)
}

/// The first ancestor of `e` that is not an implicit wrapper, with the
/// child of it on the way up.
fn user_parent(
    ast: &kiln_ast::Ast,
    parent: &std::collections::HashMap<kiln_ast::ExprId, kiln_ast::ExprId>,
    e: kiln_ast::ExprId,
) -> Option<(kiln_ast::ExprId, kiln_ast::ExprId)> {
    use kiln_ast::expr::ExprKind;
    let wrapper = |x| {
        matches!(
            ast.exprs.get(x).kind(),
            ExprKind::ImplicitCastExpr
                | ExprKind::CXXConstructExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::ConstantExpr
                | ExprKind::OpaqueValueExpr
                | ExprKind::ArrayInitLoopExpr
        )
    };
    let (mut child, mut up) = (e, parent.get(&e).copied());
    while let Some(p) = up
        && wrapper(p)
    {
        child = p;
        up = parent.get(&p).copied();
    }
    up.map(|p| (child, p))
}

/// True when name expression `e` (spelled at offset `off` of `src`) has
/// no name token of its own, so no entry joins it (spec/ast.md
/// §18.11.1's exceptions 2 to 6; the walk leaves out exception 1): a
/// declaration without a name or an implicit one (an anonymous union
/// member, a structured binding's variable and the member access on it,
/// a range-for's `__begin`), a condition variable's value, a reference
/// at a token that does not spell its name (an implicit conversion
/// function, a structured binding's `get`, a coroutine's implicit calls;
/// a user-defined literal's literal operator joins its `ud-suffix` entry
/// instead, which [`join`] checks), an operator use's
/// callee (`a + b`, `f(x)` calling `operator()`, `a = b`), and an
/// implicit capture's initializer (a capture-default's).
fn implicit_name(
    ast: &kiln_ast::Ast,
    parent: &std::collections::HashMap<kiln_ast::ExprId, kiln_ast::ExprId>,
    e: kiln_ast::ExprId,
    src: &str,
    off: u32,
) -> bool {
    use kiln_ast::decl::{DeclFlags, DeclKind};
    use kiln_ast::expr::ExprKind;
    let d = ast.exprs.decl(e);
    let dn = ast.decls.get(d);
    if dn.name().is_empty() || dn.has(DeclFlags::IMPLICIT) {
        return true;
    }
    // A reference at the declaration's own name: a condition variable's
    // value (`if (auto t = e)`).
    if ast.exprs.get(e).loc() == dn.loc() {
        return true;
    }
    // A structured binding's member access on its hidden variable.
    if ast.exprs.get(e).kind() == ExprKind::MemberExpr {
        let mut b = ast.exprs.operand(e);
        while matches!(ast.exprs.get(b).kind(), ExprKind::ImplicitCastExpr) {
            b = ast.exprs.operand(b);
        }
        if ast.exprs.get(b).kind() == ExprKind::DeclRefExpr {
            let bd = ast.decls.get(ast.exprs.decl(b));
            if bd.name().is_empty() || bd.has(DeclFlags::IMPLICIT) {
                return true;
            }
        }
    }
    // No token spelling the name at the location: sema built the
    // reference at another token (a conversion function an implicit
    // conversion calls, a
    // structured binding's `get`, a coroutine's `await_ready` at its
    // `co_await`).
    let text = src.get(off as usize..).unwrap_or("");
    let named = match (dn.kind(), dn.name().as_ident()) {
        (DeclKind::CXXDestructor, _) => text.starts_with('~'),
        (_, Some(n)) => text
            .strip_prefix(ast.symbols().as_str(n))
            .is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')),
        _ => text.starts_with("operator"),
    };
    if !named {
        return true;
    }
    let Some((child, p)) = user_parent(ast, parent, e) else { return false };
    match ast.exprs.get(p).kind() {
        ExprKind::CXXOperatorCallExpr => ast.exprs.callee(p) == child,
        ExprKind::LambdaExpr => {
            let l = ast.exprs.lambda(p);
            let inits = l.inits.map(|i| ast.lists.iter::<kiln_ast::ExprId>(i).collect::<Vec<_>>());
            inits
                .and_then(|v| v.iter().position(|&x| x == child))
                .is_some_and(|i| l.captures.get(i).is_some_and(|c| c.implicit))
        }
        _ => false,
    }
}

/// [`join`] over every `.cpp` file of `dir`: `(files, names, mismatches
/// as (file, line:col, what))`, of the join `half`.
fn run_join(dir: &Path, half: JoinHalf) -> (usize, usize, Vec<(String, String, String)>) {
    let files = cpp_files(dir);
    let base = dir.to_path_buf();
    let worker = std::thread::Builder::new().stack_size(1 << 30).spawn(move || {
        let (mut counted, mut names) = (0, 0);
        let mut bad = Vec::new();
        for f in &files {
            let Ok(src) = std::fs::read_to_string(f) else { continue };
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let shown = f.strip_prefix(&base).unwrap_or(f).display().to_string();
            let Ok(r) = std::panic::catch_unwind(|| join(&name, &src)) else {
                bad.push((shown, String::new(), "panic".into()));
                continue;
            };
            let Some(r) = r else { continue };
            let (n, b) = match half {
                JoinHalf::Names => (r.names, r.bad),
                JoinHalf::Operators => (r.opers, r.oper_bad),
                JoinHalf::Reflections => (r.reflects, r.reflect_bad),
            };
            counted += 1;
            names += n;
            bad.extend(b.into_iter().map(|(at, w)| (shown.clone(), at, w)));
        }
        (counted, names, bad)
    });
    worker.expect("a thread").join().expect("no panic")
}

/// The reflection join (§18.4.1) over the written-reference corpus and the
/// reflection directories: every `^^` has its operand's entry, marked.
#[test]
fn every_reflection_joins_its_operands_entry() {
    let mut dirs = vec!["written_refs"];
    dirs.extend_from_slice(REFLECTION);
    let (mut files, mut reflects, mut bad) = (0, 0, Vec::new());
    for d in dirs {
        let (c, n, b) = run_join(&conformance().join(d), JoinHalf::Reflections);
        files += c;
        reflects += n;
        bad.extend(b.into_iter().map(|(f, at, w)| format!("{d}/{f}:{at}: {w}")));
    }
    eprintln!("reflection join: {files} files, {reflects} reflections, {} mismatches", bad.len());
    assert!(bad.is_empty(), "{} mismatches:\n{}", bad.len(), bad.join("\n"));
    assert!(reflects > 100, "the corpus has reflections of names ({reflects})");
}

/// The join over the written-reference corpus, the pinned and the
/// reflection directories.
#[test]
fn every_name_expression_joins_its_entry() {
    let mut dirs = vec!["written_refs"];
    dirs.extend_from_slice(PINNED);
    dirs.extend_from_slice(REFLECTION);
    let (mut files, mut names, mut bad) = (0, 0, Vec::new());
    for d in dirs {
        let (c, n, b) = run_join(&conformance().join(d), JoinHalf::Names);
        files += c;
        names += n;
        bad.extend(b.into_iter().map(|(f, at, w)| format!("{d}/{f}:{at}: {w}")));
    }
    eprintln!("join: {files} files, {names} name expressions, {} mismatches", bad.len());
    assert!(names > 1000, "the corpus has name expressions ({names})");
    assert!(bad.is_empty(), "{} mismatches:\n{}", bad.len(), bad.join("\n"));
}

/// The join over the `.cpp` files of `KILN_REFS_DIR`.
#[test]
#[ignore = "set KILN_REFS_DIR to a directory of sources"]
fn every_name_expression_joins_its_entry_in_a_directory() {
    let Ok(dir) = std::env::var("KILN_REFS_DIR") else { return };
    let (files, names, bad) = run_join(Path::new(&dir), JoinHalf::Names);
    eprintln!("join: {files} files, {names} name expressions, {} mismatches", bad.len());
    for (f, at, w) in &bad {
        eprintln!("{f}:{at}: {w}");
    }
    if std::env::var_os("KILN_REFS_STRICT").is_some() {
        assert!(bad.is_empty(), "{} mismatches", bad.len());
    }
}

/// The operator join (spec/ast.md §18.13.7) over the written-reference
/// corpus and the pinned directories.
#[test]
fn every_operator_use_joins_its_entries() {
    let mut dirs = vec!["written_refs"];
    dirs.extend_from_slice(PINNED);
    let (mut files, mut opers, mut bad) = (0, 0, Vec::new());
    for d in dirs {
        let (c, n, b) = run_join(&conformance().join(d), JoinHalf::Operators);
        files += c;
        opers += n;
        bad.extend(b.into_iter().map(|(f, at, w)| format!("{d}/{f}:{at}: {w}")));
    }
    eprintln!("operator join: {files} files, {opers} operator calls, {} mismatches", bad.len());
    assert!(opers > 100, "the corpus has operator calls ({opers})");
    assert!(bad.is_empty(), "{} mismatches:\n{}", bad.len(), bad.join("\n"));
}

// ---------------------------------------------------------------------

/// `(entries with a set, rows checked, mismatches as (line:col, what))`.
type SetReport = (usize, usize, Vec<(String, String)>);

/// The join of spec/ast.md §18.12.4 over `src` (named `name`): every
/// per-specialization row of an entry with a found set selected an
/// element of the set (`Ast::spec_origin`), or, found by
/// argument-dependent lookup alone, one that is not an element of a set
/// with `ADL`; and so does every keyed row (§18.14.2) that is not
/// `SUBST_DEPENDENT`, parsed with the substitution keys on. Sets with
/// `DEPENDENT_BASE` or `UNRESOLVED_USING`, a member of a closure type and
/// a file with errors (`None`) are the documented exceptions.
fn definition_sets(name: &str, src: &str) -> Option<SetReport> {
    use kiln_ast::written_refs::{
        REF_UNRESOLVED, RefLookup, RefRole, SPEC_BUILTIN, SUBST_DEPENDENT, SpecRef,
    };
    let sm = SourceManager::new();
    let main = sm.add_virtual(name, src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { written_ref_keys: true, ..parse_options(None) };
    let pp = preprocessor(&sm, &engine, &interner, main, None);
    let target = Target::for_arch(Arch::X86_64);
    let limits = ConstexprLimits::default();
    let (tu, _) = parse_preprocessed(pp, Arc::clone(&interner), &engine, target, &opts, limits);
    if engine.error_count() > 0 {
        return None;
    }
    let ast = &tu.ast;
    let refs = &ast.written_refs;
    let name_of = |d| {
        let mut s = String::new();
        kiln_ast::types::TypeNames::write_decl_name(ast, d, true, &mut s);
        s
    };
    let sets = refs.found_rows().len();
    let (mut checked, mut bad) = (0, Vec::new());
    // The keyed rows as rows of their template, the join's subject.
    let keyed = refs.subst_keys().flat_map(|(id, k)| {
        refs.subst_rows(id).iter().filter(|r| r.flags & SUBST_DEPENDENT == 0).map(|r| SpecRef {
            entry: r.entry,
            spec: k.template,
            entity: r.entity,
            found: r.found,
            adl: r.adl,
            routes: r.routes,
            udir: r.udir,
            naming_class: r.naming_class,
            flags: r.flags,
            how: r.how,
            unkeyed: 0,
        })
    });
    let rows: Vec<SpecRef> = refs.specs().map(|(_, r)| *r).chain(keyed).collect();
    for r in &rows {
        let Some(set) = refs.found_at_definition(r.entry) else { continue };
        if set.dependent_base() || set.unresolved_using() || r.flags & REF_UNRESOLVED != 0 {
            continue;
        }
        // A built-in operator selects no declaration, and an operator
        // function or conversion function chosen as a member is looked up
        // in the operand's class at instantiation ([over.match.oper]/3.1,
        // [over.call.object]/2), never in the definition's set (§18.12.4's
        // exceptions).
        if r.flags & SPEC_BUILTIN != 0
            || (r.how == RefLookup::Member && refs.get(r.entry).role == RefRole::Operator)
        {
            continue;
        }
        checked += 1;
        let origin = ast.spec_origin(r);
        let what = if r.how == RefLookup::Adl {
            match origin {
                _ if !set.adl() => "found by argument-dependent lookup, the set has no ADL".into(),
                Some(o) if set.contains(o) => {
                    format!(
                        "'{}' found by argument-dependent lookup only, but in the set",
                        name_of(o)
                    )
                }
                _ => continue,
            }
        } else {
            // A member of a closure type: the lambda-expression of a
            // specialization defines a new closure type, with no link to
            // the pattern's (§18.12.4's exception).
            let closure = |o| {
                let c = ast.decls.get(o).ctx();
                c.and_then(|c| ast.decls.record(c)).is_some_and(|r| r.lambda.is_some())
            };
            match origin {
                Some(o) if set.contains(o) || closure(o) => continue,
                Some(o) => {
                    let kinds: Vec<_> =
                        set.decls.iter().map(|e| ast.decls.get(e.decl).kind()).collect();
                    let k = ast.decls.get(o).kind();
                    format!("'{}' ({k:?}, {:?}) is not in the set {kinds:?}", name_of(o), r.how)
                }
                None => format!("a row naming nothing ({:?})", r.how),
            }
        };
        let at = spelled(&sm, Scope::Main(main), refs.name_lo(r.entry))
            .map(|a| line_col(&sm, Scope::Main(main), a))
            .unwrap_or_default();
        bad.push((at, what));
    }
    Some((sets, checked, bad))
}

/// [`definition_sets`] over every `.cpp` file of `dir`: `(entries with a
/// set, rows checked, mismatches as (file, line:col, what))`.
fn run_definition_sets(dir: &Path) -> (usize, usize, Vec<(String, String, String)>) {
    let files = cpp_files(dir);
    let base = dir.to_path_buf();
    let worker = std::thread::Builder::new().stack_size(1 << 30).spawn(move || {
        let (mut sets, mut rows) = (0, 0);
        let mut bad = Vec::new();
        for f in &files {
            let Ok(src) = std::fs::read_to_string(f) else { continue };
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let shown = f.strip_prefix(&base).unwrap_or(f).display().to_string();
            let Ok(r) = std::panic::catch_unwind(|| definition_sets(&name, &src)) else {
                bad.push((shown, String::new(), "panic".into()));
                continue;
            };
            let Some((s, n, b)) = r else { continue };
            sets += s;
            rows += n;
            bad.extend(b.into_iter().map(|(at, w)| (shown.clone(), at, w)));
        }
        (sets, rows, bad)
    });
    worker.expect("a thread").join().expect("no panic")
}

/// WP-3699: `ident :` is excused only for actual `LabelStmt` definitions,
/// never for non-label positions before a single `:` (`a ? b : c`, `case X:`,
/// `case A ... B:`, bit-fields, enum underlying types, base-specifiers,
/// range-for variables, GNU field designators).
#[test]
fn ident_before_colon_excuse_only_covers_label_defs() {
    let src = "\
using U = unsigned;
enum E : U;
enum E : U { A = 1, B = 3, X = 5 };
struct Base {};
struct Der : Base {};
struct Bits { int bf : 4; };
struct Pt { int fx; };
int f(int c, int b, int d, int v) {
  int r = c ? b : d;
  Pt p = { fx: 1 };
  int arr[2] = { 1, 2 };
  for (auto item : arr) { r += item; }
  switch (v) {
    case X: r += 1; break;
    case A ... B: r += 2; break;
    default: break;
  }
  lbl: ;
  goto fwd;
  fwd: ;
  [[maybe_unused]] albl: ;
  { __label__ ll; goto ll; ll: ; }
  return r + p.fx;
}
template <class T> void tf() {
  tlbl: ;
}
";
    let report = account("colon.cpp", src);
    assert!(!report.skipped);
    assert!(report.left.is_empty(), "uncovered identifiers: {:?}", report.left);

    // Confirm `label_def_locs` matches ONLY the 5 real `LabelStmt` definitions,
    // never any of the non-label `ident :` tokens above.
    let sm = SourceManager::new();
    let main = sm.add_virtual("colon.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink);
    let opts = parse_options(None);
    let pp = preprocessor(&sm, &engine, &interner, main, None);
    let (tu, _) = parse_preprocessed(
        pp,
        Arc::clone(&interner),
        &engine,
        Target::for_arch(Arch::X86_64),
        &opts,
        ConstexprLimits::default(),
    );
    assert_eq!(engine.error_count(), 0);
    let ids = idents(&sm, &interner, main, Scope::Main(main), None, &opts);
    let defs = label_def_locs(&sm, Scope::Main(main), &tu);
    let mut excused: Vec<&str> =
        ids.iter().filter(|i| defs.contains(&i.at)).map(|i| interner.as_str(i.sym)).collect();
    excused.sort_unstable();
    assert_eq!(excused, vec!["albl", "fwd", "lbl", "ll", "tlbl"]);
}

/// §18.12.4 over the written-reference corpus and the pinned directories.
#[test]
fn spec_rows_agree_with_definition_sets() {
    let mut dirs = vec!["written_refs"];
    dirs.extend_from_slice(PINNED);
    let (mut sets, mut rows, mut bad) = (0, 0, Vec::new());
    for d in dirs {
        let (s, n, b) = run_definition_sets(&conformance().join(d));
        sets += s;
        rows += n;
        bad.extend(b.into_iter().map(|(f, at, w)| format!("{d}/{f}:{at}: {w}")));
    }
    eprintln!("definition sets: {sets} entries with a set, {rows} rows, {} mismatches", bad.len());
    assert!(sets > 50 && rows > 50, "the corpus has found sets ({sets}) and rows ({rows})");
    assert!(bad.is_empty(), "{} mismatches:\n{}", bad.len(), bad.join("\n"));
}

// ---------------------------------------------------------------------
// The node-to-set join (spec/ast.md §18.12.4.1, WP-3717)
// ---------------------------------------------------------------------

/// Counts collected by [`pattern_node_join`] over one or more TUs.
#[derive(Default)]
struct NodeJoinCounts {
    tus: usize,
    ule_adl_total: usize,
    ule_joined: usize,
    non_adl_ule_checked: usize,
    exc_ule_resolved_at_def: usize,
    exc_ule_failed_call: usize,
    exc_ule_synthetic_subscript: usize,
    exc_ule_unattached: usize,
    exc_ule_rebuilt_call: usize,
    exc_ule_sfinae_recovery: usize,
    exc_ule_table_only: usize,
    oper_total: usize,
    oper_joined: usize,
    oper_tokens_joined: usize,
    exc_oper_rebuilt_subst: usize,
    exc_oper_rebuilt_builtin_nttp: usize,
    exc_oper_table_only: usize,
    exc_oper_coyield: usize,
    rev_adl_total: usize,
    rev_joined: usize,
}

impl NodeJoinCounts {
    fn merge(&mut self, other: &Self) {
        self.tus += other.tus;
        self.ule_adl_total += other.ule_adl_total;
        self.ule_joined += other.ule_joined;
        self.non_adl_ule_checked += other.non_adl_ule_checked;
        self.exc_ule_resolved_at_def += other.exc_ule_resolved_at_def;
        self.exc_ule_failed_call += other.exc_ule_failed_call;
        self.exc_ule_synthetic_subscript += other.exc_ule_synthetic_subscript;
        self.exc_ule_unattached += other.exc_ule_unattached;
        self.exc_ule_rebuilt_call += other.exc_ule_rebuilt_call;
        self.exc_ule_sfinae_recovery += other.exc_ule_sfinae_recovery;
        self.exc_ule_table_only += other.exc_ule_table_only;
        self.oper_total += other.oper_total;
        self.oper_joined += other.oper_joined;
        self.oper_tokens_joined += other.oper_tokens_joined;
        self.exc_oper_rebuilt_subst += other.exc_oper_rebuilt_subst;
        self.exc_oper_rebuilt_builtin_nttp += other.exc_oper_rebuilt_builtin_nttp;
        self.exc_oper_table_only += other.exc_oper_table_only;
        self.exc_oper_coyield += other.exc_oper_coyield;
        self.rev_adl_total += other.rev_adl_total;
        self.rev_joined += other.rev_joined;
    }
}

/// The normalized §18.12.3 elements of an `UnresolvedLookupExpr`.
fn expected_ule_found(
    ast: &kiln_ast::Ast,
    e: kiln_ast::ExprId,
) -> Vec<kiln_ast::written_refs::FoundDecl> {
    use kiln_ast::written_refs::FoundDecl;
    ast.unresolved_found_pairs(e)
        .map(|(d, shadow)| {
            let target = ast.strip_shadow(d);
            let decl = ast.first(target);
            let found = shadow.unwrap_or(d);
            FoundDecl { decl, found }
        })
        .collect()
}

/// The normalized §18.12.3 elements of a dependent operator's candidates.
fn expected_oper_found(
    ast: &kiln_ast::Ast,
    cands: &[kiln_ast::oper_lookup::OperCandidate],
) -> Vec<kiln_ast::written_refs::FoundDecl> {
    use kiln_ast::written_refs::FoundDecl;
    cands
        .iter()
        .map(|c| {
            let target = ast.strip_shadow(c.decl);
            let decl = ast.first(target);
            FoundDecl { decl, found: c.found }
        })
        .collect()
}

/// Checks spec/ast.md §18.12.4.1 on one TU (`src`, named `name`):
/// - Every ADL `UnresolvedLookupExpr` and every expression with
///   `Ast::dependent_oper_candidates(e) == Some(_)` joins its `DEPENDENT`
///   written-reference entry (one per operator token for a binary fold)
///   whose `found_at_definition` equals the node's own normalized
///   declarations with `ADL` set, or falls into one of the stated,
///   client-visible exceptions.
/// - Every non-ADL `UnresolvedLookupExpr` that is a pattern node of a
///   `DEPENDENT` entry with a found set has `ADL` clear (and matching
///   declarations when written).
/// - Reverse: every `DEPENDENT` entry whose found set carries `ADL` has
///   pattern node(s) of those kinds (or `DependentCoawaitExpr`).
///
/// Returns `None` when the file has errors and `allow_errors` is false.
#[allow(clippy::too_many_lines, reason = "checks both forward directions and the reverse join")]
fn pattern_node_join(
    name: &str,
    src: &str,
    allow_errors: bool,
) -> Option<(NodeJoinCounts, Vec<(String, String)>)> {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::expr::ExprKind;
    use kiln_ast::names::{DeclName, OverloadedOperator as OO};
    use kiln_ast::written_refs::{
        PatternNode, REF_DEPENDENT, REF_UNRESOLVED, RefRole, WrittenRefId,
    };
    use std::collections::HashMap;

    let sm = SourceManager::new();
    let main = sm.add_virtual(name, src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { written_ref_keys: true, ..parse_options(None) };
    let pp = preprocessor(&sm, &engine, &interner, main, None);
    let target = Target::for_arch(Arch::X86_64);
    let limits = ConstexprLimits::default();
    let (tu, _) = parse_preprocessed(pp, Arc::clone(&interner), &engine, target, &opts, limits);
    if !allow_errors && engine.error_count() > 0 {
        return None;
    }

    let ast = &tu.ast;
    let refs = &ast.written_refs;
    let dopts = kiln_ast::dump::DumpOptions {
        sources: Some(&sm),
        main_file: Some(main),
        ..Default::default()
    };
    let mut written: HashSet<kiln_ast::ExprId> = HashSet::new();
    kiln_ast::dump::for_each_written_expr(ast, &dopts, |e, _| {
        written.insert(e);
    });

    let mut parent_expr: HashMap<kiln_ast::ExprId, kiln_ast::ExprId> = HashMap::new();
    let mut kids = Vec::new();
    for raw in 1..=ast.exprs.len() as u32 {
        let e = kiln_ast::ExprId::new(raw);
        kids.clear();
        ast.exprs.children_into(e, &ast.lists, &mut kids);
        for &k in &kids {
            parent_expr.entry(k).or_insert(e);
        }
    }

    let mut type_exprs: HashSet<kiln_ast::ExprId> = HashSet::new();
    let mut tbuf = Vec::new();
    for i in 1..=ast.types.len() as u32 {
        if let Some(tid) = kiln_ast::TypeId::try_new(i) {
            tbuf.clear();
            ast.types.written_exprs(kiln_ast::QualType::unqual(tid), &mut tbuf);
            type_exprs.extend(tbuf.iter().copied());
        }
    }

    let mut by_entry: HashMap<WrittenRefId, Vec<PatternNode>> = HashMap::new();
    let mut by_expr: HashMap<kiln_ast::ExprId, Vec<(PatternNode, WrittenRefId)>> = HashMap::new();
    let mut pattern_expr_locs: HashSet<Loc> = HashSet::new();
    let mut pattern_oper_locs: HashSet<Loc> = HashSet::new();
    for (pn, id) in refs.pattern_nodes() {
        by_entry.entry(id).or_default().push(pn);
        match pn {
            PatternNode::Expr(e) => {
                by_expr.entry(e).or_default().push((pn, id));
                pattern_expr_locs.insert(ast.exprs.get(e).loc());
            }
            PatternNode::Oper(e, _) => {
                by_expr.entry(e).or_default().push((pn, id));
                pattern_oper_locs.insert(ast.exprs.get(e).loc());
            }
            _ => {}
        }
    }

    // Locations of `DEPENDENT` entries that have neither a pattern node nor a
    // found set: names parsed for the table alone (§18.8, `set_pattern_nodes(false)`).
    let mut table_only_locs: HashSet<Loc> = HashSet::new();
    let mut written_nttp_refs = HashSet::new();
    for (id, r) in refs.iter() {
        if r.flags & REF_DEPENDENT != 0
            && refs.found_at_definition(id).is_none()
            && !by_entry.contains_key(&id)
        {
            table_only_locs.insert(refs.name_lo(id));
        }
        if r.role == RefRole::Expr
            && let Some(d) = r.entity
            && ast.decls.get(d).kind() == DeclKind::NonTypeTemplateParm
        {
            written_nttp_refs.insert((refs.name_lo(id), d));
        }
    }

    let root_of = |mut e: kiln_ast::ExprId| {
        while let Some(&p) = parent_expr.get(&e) {
            e = p;
        }
        e
    };
    let loc_str = |loc: Loc| {
        spelled(&sm, Scope::Main(main), loc)
            .map(|a| line_col(&sm, Scope::Main(main), a))
            .unwrap_or_default()
    };

    let mut counts = NodeJoinCounts { tus: 1, ..Default::default() };
    let mut bad = Vec::new();
    let mut builtin_nttp_operators = HashSet::new();

    for raw in 1..=ast.exprs.len() as u32 {
        let e = kiln_ast::ExprId::new(raw);
        let n = ast.exprs.get(e);
        let in_w = written.contains(&e);
        let at = || loc_str(n.loc());

        // An arithmetic parameter gives its written unary operator a
        // fixed built-in meaning, even when the parameter's value depends
        // on a template argument. Record its token and the exact operand
        // that a later partial substitution can replace.
        if n.kind() == ExprKind::UnaryOperator && !n.is_type_dependent() {
            let operand = ast.exprs.operand(e);
            let o = ast.exprs.get(operand);
            if o.kind() == ExprKind::DeclRefExpr && ast.types.is_arithmetic(o.ty()) {
                let param = ast.exprs.decl(operand);
                if written_nttp_refs.contains(&(o.loc(), param)) {
                    builtin_nttp_operators.insert((n.loc(), n.aux(), o.loc(), param));
                }
            }
        }

        // 1. ADL UnresolvedLookupExpr
        if n.kind() == ExprKind::UnresolvedLookupExpr && n.aux() != 0 {
            counts.ule_adl_total += 1;
            let expected = expected_ule_found(ast, e);
            if let Some(id) = refs.pattern_entry(PatternNode::Expr(e)) {
                let entries = by_expr.get(&e).map_or(&[][..], Vec::as_slice);
                if entries != [(PatternNode::Expr(e), id)] {
                    bad.push((
                        at(),
                        format!(
                            "ADL UnresolvedLookupExpr mapped to {} pattern nodes",
                            entries.len()
                        ),
                    ));
                    continue;
                }
                let r = refs.get(id);
                if r.flags & REF_DEPENDENT == 0 {
                    if r.entity.is_some() && refs.found_at_definition(id).is_none() {
                        counts.exc_ule_resolved_at_def += 1;
                    } else if r.flags & REF_UNRESOLVED != 0
                        && refs.found_at_definition(id).is_none()
                    {
                        counts.exc_ule_failed_call += 1;
                    } else {
                        bad.push((
                            at(),
                            format!(
                                "ADL UnresolvedLookupExpr entry is non-dependent (flags={:#x}, entity={:?}, set={})",
                                r.flags,
                                r.entity,
                                refs.found_at_definition(id).is_some()
                            ),
                        ));
                    }
                    continue;
                }
                match refs.found_at_definition(id) {
                    None => bad.push((
                        at(),
                        "ADL UnresolvedLookupExpr DEPENDENT entry has no found set".into(),
                    )),
                    Some(set) => {
                        if !set.adl() {
                            bad.push((
                                at(),
                                format!(
                                    "ADL UnresolvedLookupExpr set missing ADL flag ({:#x})",
                                    set.flags
                                ),
                            ));
                        } else if set.decls != expected.as_slice() {
                            bad.push((
                                at(),
                                format!(
                                    "ADL UnresolvedLookupExpr set {:?} != node decls {:?}",
                                    set.decls, expected
                                ),
                            ));
                        } else {
                            counts.ule_joined += 1;
                        }
                    }
                }
            } else {
                let parent = parent_expr.get(&e).copied();
                let pkind = parent.map(|p| ast.exprs.get(p).kind());
                let root = root_of(e);
                let unattached_root = !written.contains(&root) && !type_exprs.contains(&root);
                if parent.is_some_and(|p| {
                    ast.exprs.get(p).kind() == ExprKind::CXXOperatorCallExpr
                        && ast.exprs.callee(p) == e
                }) && ast.unresolved_name(e) == DeclName::operator(OO::Subscript)
                {
                    counts.exc_ule_synthetic_subscript += 1;
                } else if !in_w && parent.is_none() {
                    counts.exc_ule_unattached += 1;
                } else if !in_w && unattached_root && table_only_locs.contains(&n.loc()) {
                    counts.exc_ule_table_only += 1;
                } else if !in_w
                    && pkind == Some(ExprKind::RecoveryExpr)
                    && pattern_expr_locs.contains(&n.loc())
                {
                    counts.exc_ule_sfinae_recovery += 1;
                } else if !in_w
                    && pkind == Some(ExprKind::CallExpr)
                    && pattern_expr_locs.contains(&n.loc())
                {
                    counts.exc_ule_rebuilt_call += 1;
                } else if allow_errors && pkind == Some(ExprKind::RecoveryExpr) {
                    counts.exc_ule_failed_call += 1;
                } else {
                    bad.push((
                        at(),
                        format!(
                            "ADL UnresolvedLookupExpr has no pattern entry (written={in_w}, parent={pkind:?})"
                        ),
                    ));
                }
            }
        }

        // 1b. Non-ADL UnresolvedLookupExpr with a DEPENDENT pattern entry:
        // its found set must NOT carry ADL (and when written, must match its decls).
        if n.kind() == ExprKind::UnresolvedLookupExpr
            && n.aux() == 0
            && let Some(id) = refs.pattern_entry(PatternNode::Expr(e))
            && refs.get(id).flags & REF_DEPENDENT != 0
            && let Some(set) = refs.found_at_definition(id)
        {
            counts.non_adl_ule_checked += 1;
            if set.adl() {
                bad.push((at(), "non-ADL UnresolvedLookupExpr has FOUND_ADL set".into()));
            } else if in_w {
                let expected = expected_ule_found(ast, e);
                if set.decls != expected.as_slice() {
                    bad.push((
                        at(),
                        format!(
                            "non-ADL UnresolvedLookupExpr set {:?} != node decls {:?}",
                            set.decls, expected
                        ),
                    ));
                }
            }
        }

        // 2. Dependent operator node (`Ast::dependent_oper_candidates(e) == Some(_)`)
        if let Some(cands) = ast.dependent_oper_candidates(e) {
            counts.oper_total += 1;
            let expected = expected_oper_found(ast, cands);
            // A binary fold-expression has two operator tokens (slots 0 and 1);
            // a still-dependent `BinaryOperator` rebuilt from expanding one
            // (e.g. `(t + ... + u)` in a generic lambda) carries both slots so
            // the inner instantiation records rows for both tokens.
            let two_slots = (n.kind() == ExprKind::CXXFoldExpr && n.a() != 0 && n.b() != 0)
                || (!in_w
                    && n.kind() == ExprKind::BinaryOperator
                    && refs.pattern_entry(PatternNode::Oper(e, 1)).is_some());
            let slots: &[u8] = if two_slots { &[0, 1] } else { &[0] };
            if refs.pattern_entry(PatternNode::Oper(e, 0)).is_some() {
                let entries = by_expr.get(&e).map_or(&[][..], Vec::as_slice);
                if entries.len() != slots.len()
                    || !entries
                        .iter()
                        .all(|(pn, _)| matches!(pn, PatternNode::Oper(x, _) if *x == e))
                {
                    bad.push((
                        at(),
                        format!(
                            "{:?} mapped to {} pattern nodes (expected {})",
                            n.kind(),
                            entries.len(),
                            slots.len()
                        ),
                    ));
                    continue;
                }
                let mut ok = true;
                for &slot in slots {
                    let Some(id) = refs.pattern_entry(PatternNode::Oper(e, slot)) else {
                        bad.push((at(), format!("{:?} missing slot {slot}", n.kind())));
                        ok = false;
                        continue;
                    };
                    let r = refs.get(id);
                    if r.flags & REF_DEPENDENT == 0 {
                        bad.push((
                            at(),
                            format!("{:?} slot {slot} entry is not DEPENDENT", n.kind()),
                        ));
                        ok = false;
                        continue;
                    }
                    match refs.found_at_definition(id) {
                        None => {
                            bad.push((
                                at(),
                                format!("{:?} slot {slot} has no found set", n.kind()),
                            ));
                            ok = false;
                        }
                        Some(set) => {
                            if !set.adl() {
                                bad.push((
                                    at(),
                                    format!("{:?} slot {slot} set missing ADL flag", n.kind()),
                                ));
                                ok = false;
                            } else if set.decls != expected.as_slice() {
                                bad.push((
                                    at(),
                                    format!(
                                        "{:?} slot {slot} set {:?} != oper candidates {:?}",
                                        n.kind(),
                                        set.decls,
                                        expected
                                    ),
                                ));
                                ok = false;
                            }
                        }
                    }
                }
                if ok {
                    counts.oper_joined += 1;
                    counts.oper_tokens_joined += slots.len();
                }
            } else {
                let root = root_of(e);
                let unattached_root = !written.contains(&root) && !type_exprs.contains(&root);
                if !in_w && unattached_root && table_only_locs.contains(&n.loc()) {
                    counts.exc_oper_table_only += 1;
                } else if !in_w && pattern_oper_locs.contains(&n.loc()) {
                    counts.exc_oper_rebuilt_subst += 1;
                } else if !in_w && n.kind() == ExprKind::UnaryOperator && {
                    let operand = ast.exprs.operand(e);
                    let o = ast.exprs.get(operand);
                    o.kind() == ExprKind::SubstNonTypeTemplateParmExpr
                        && builtin_nttp_operators.contains(&(
                            n.loc(),
                            n.aux(),
                            o.loc(),
                            ast.exprs.subst_parameter(operand),
                        ))
                } {
                    counts.exc_oper_rebuilt_builtin_nttp += 1;
                } else if n.kind() == ExprKind::CoyieldExpr {
                    // `co_yield` records its `operator co_await` lookup set for
                    // two-phase lookup (WP-3805) but has no written-ref entry
                    // of its own (it is token-less, §18.13.6).
                    counts.exc_oper_coyield += 1;
                } else {
                    bad.push((
                        at(),
                        format!(
                            "dependent operator {:?} has no pattern entry (written={in_w})",
                            n.kind()
                        ),
                    ));
                }
            }
        }
    }

    // 3. Reverse: every DEPENDENT entry with an ADL found set
    for (id, r) in refs.iter() {
        if r.flags & REF_DEPENDENT == 0 {
            continue;
        }
        let Some(set) = refs.found_at_definition(id) else { continue };
        if !set.adl() {
            continue;
        }
        counts.rev_adl_total += 1;
        let at = || loc_str(refs.name_lo(id));
        let pns = by_entry.get(&id).map_or(&[][..], Vec::as_slice);
        if pns.is_empty() {
            bad.push((at(), format!("DEPENDENT+ADL entry ({:?}) has no pattern node", r.role)));
            continue;
        }
        let mut saw_primary = false;
        let mut ok = true;
        for &pn in pns {
            match pn {
                PatternNode::Expr(e) => {
                    saw_primary = true;
                    let en = ast.exprs.get(e);
                    if en.kind() != ExprKind::UnresolvedLookupExpr || en.aux() == 0 {
                        bad.push((
                            at(),
                            format!(
                                "DEPENDENT+ADL entry points to non-ADL {:?} (aux={})",
                                en.kind(),
                                en.aux()
                            ),
                        ));
                        ok = false;
                    } else if expected_ule_found(ast, e).as_slice() != set.decls {
                        bad.push((
                            at(),
                            "DEPENDENT+ADL entry set disagrees with its ULE node".into(),
                        ));
                        ok = false;
                    }
                }
                PatternNode::Oper(e, _) => {
                    saw_primary = true;
                    if let Some(cands) = ast.dependent_oper_candidates(e) {
                        if expected_oper_found(ast, cands).as_slice() != set.decls {
                            bad.push((
                                at(),
                                "DEPENDENT+ADL entry set disagrees with its oper candidates".into(),
                            ));
                            ok = false;
                        }
                    } else {
                        bad.push((
                            at(),
                            format!(
                                "DEPENDENT+ADL entry points to {:?} without dependent_oper_candidates",
                                ast.exprs.get(e).kind()
                            ),
                        ));
                        ok = false;
                    }
                }
                // `PatternNode::ExprRow` (calls/operators) and
                // `PatternNode::ExprType` (`sizeof(e)` / `typeid(e)`) are
                // auxiliary selection-place links (WP-4790); the entry must
                // still carry its primary `Expr`/`Oper` join node.
                PatternNode::ExprRow(_) | PatternNode::ExprType(_) => {}
                other => {
                    bad.push((
                        at(),
                        format!("DEPENDENT+ADL entry has unexpected pattern node {other:?}"),
                    ));
                    ok = false;
                }
            }
        }
        if !saw_primary {
            bad.push((
                at(),
                format!("DEPENDENT+ADL entry ({:?}) has no primary pattern node", r.role),
            ));
            ok = false;
        }
        if ok {
            counts.rev_joined += 1;
        }
    }

    Some((counts, bad))
}

/// [`pattern_node_join`] over every `.cpp` file of `dir`.
fn run_pattern_node_join(dir: &Path) -> (NodeJoinCounts, Vec<(String, String, String)>) {
    let files = cpp_files(dir);
    let base = dir.to_path_buf();
    let worker = std::thread::Builder::new().stack_size(1 << 30).spawn(move || {
        let mut counts = NodeJoinCounts::default();
        let mut bad = Vec::new();
        for f in &files {
            let Ok(src) = std::fs::read_to_string(f) else { continue };
            let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let shown = f.strip_prefix(&base).unwrap_or(f).display().to_string();
            let Ok(r) = std::panic::catch_unwind(|| pattern_node_join(&name, &src, false)) else {
                bad.push((shown, String::new(), "panic".into()));
                continue;
            };
            let Some((c, b)) = r else { continue };
            counts.merge(&c);
            bad.extend(b.into_iter().map(|(at, w)| (shown.clone(), at, w)));
        }
        (counts, bad)
    });
    worker.expect("a thread").join().expect("no panic")
}

/// Known mismatches of [`pattern_nodes_join_definition_sets`], sorted, each
/// as often as it occurs (WP-6763): the call `g(x)` of a generic lambda in a
/// function template's specialization, where `g` names a block-scope
/// using-declaration. The rebuilt node lost the using-shadow (spec/ast.md
/// §8.8); the entry has it. The fix empties this list.
const KNOWN_GAP_WP6763: &[&str] = &[
    "namespace.udecl/block-using-later-declarations.cpp:25:42: ADL UnresolvedLookupExpr set [FoundDecl { decl: DeclId(#0), found: DeclId(#1) }] != node decls [FoundDecl { decl: DeclId(#0), found: DeclId(#0) }]",
    "namespace.udecl/block-using-later-declarations.cpp:25:42: DEPENDENT+ADL entry set disagrees with its ULE node",
    "written_refs/block-using-selected-callee.cpp:23:30: ADL UnresolvedLookupExpr set [FoundDecl { decl: DeclId(#0), found: DeclId(#1) }] != node decls [FoundDecl { decl: DeclId(#0), found: DeclId(#0) }]",
    "written_refs/block-using-selected-callee.cpp:23:30: ADL UnresolvedLookupExpr set [FoundDecl { decl: DeclId(#0), found: DeclId(#1) }] != node decls [FoundDecl { decl: DeclId(#0), found: DeclId(#0) }]",
    "written_refs/block-using-selected-callee.cpp:23:30: DEPENDENT+ADL entry set disagrees with its ULE node",
    "written_refs/block-using-selected-callee.cpp:23:30: DEPENDENT+ADL entry set disagrees with its ULE node",
];

/// `s` with each distinct `DeclId(<number>)` numbered by its first use
/// (`DeclId(#0)`): which ids are equal, not their target-dependent values.
fn ids_by_first_use(s: &str) -> String {
    use std::fmt::Write as _;
    let mut seen: Vec<&str> = Vec::new();
    let mut parts = s.split("DeclId(");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let (id, rest) = part.split_once(')').expect("a closed DeclId");
        let n = seen.iter().position(|&x| x == id).unwrap_or_else(|| {
            seen.push(id);
            seen.len() - 1
        });
        let _ = write!(out, "DeclId(#{n}){rest}");
    }
    out
}

/// §18.12.4.1 (WP-3717) over the written-reference corpus and the pinned
/// directories: every ADL `UnresolvedLookupExpr` and every dependent
/// operator node with `Ast::dependent_oper_candidates` joins its
/// `DEPENDENT` entry and definition found set (and vice versa).
#[test]
fn pattern_nodes_join_definition_sets() {
    let mut dirs = vec!["written_refs"];
    dirs.extend_from_slice(PINNED);
    let mut counts = NodeJoinCounts::default();
    let mut bad = Vec::new();
    for d in dirs {
        let (c, b) = run_pattern_node_join(&conformance().join(d));
        counts.merge(&c);
        bad.extend(b.into_iter().map(|(f, at, w)| format!("{d}/{f}:{at}: {w}")));
    }
    eprintln!(
        "pattern-node join: {} TUs | ULE(ADL)={} (joined={}, non-ADL checked={}, \
         exc: resolved_at_def={}, failed_call={}, synthetic_subscript={}, unattached={}, \
         rebuilt_call={}, sfinae_recovery={}, table_only={}) | \
         oper={} (joined={} [{} tokens], exc: rebuilt_subst={}, rebuilt_builtin_nttp={}, table_only={}, coyield={}) | \
         reverse DEPENDENT+ADL={} (joined={}) | {} mismatches",
        counts.tus,
        counts.ule_adl_total,
        counts.ule_joined,
        counts.non_adl_ule_checked,
        counts.exc_ule_resolved_at_def,
        counts.exc_ule_failed_call,
        counts.exc_ule_synthetic_subscript,
        counts.exc_ule_unattached,
        counts.exc_ule_rebuilt_call,
        counts.exc_ule_sfinae_recovery,
        counts.exc_ule_table_only,
        counts.oper_total,
        counts.oper_joined,
        counts.oper_tokens_joined,
        counts.exc_oper_rebuilt_subst,
        counts.exc_oper_rebuilt_builtin_nttp,
        counts.exc_oper_table_only,
        counts.exc_oper_coyield,
        counts.rev_adl_total,
        counts.rev_joined,
        bad.len(),
    );
    assert!(
        counts.ule_joined > 100 && counts.oper_joined > 100 && counts.rev_joined > 100,
        "the corpus has joined ULEs ({}), operators ({}), and reverse entries ({})",
        counts.ule_joined,
        counts.oper_joined,
        counts.rev_joined,
    );
    let mut bad: Vec<String> = bad.iter().map(|b| ids_by_first_use(b)).collect();
    bad.sort();
    assert_eq!(bad, KNOWN_GAP_WP6763, "mismatches (left) against the known ones (right)");

    // Also verify the failed-call (`UNRESOLVED`) exception explicitly on
    // `written_refs/unresolved.cpp` (which has intentional compile errors).
    let unresolved_path = conformance().join("written_refs/unresolved.cpp");
    let unresolved_src = std::fs::read_to_string(&unresolved_path).expect("unresolved.cpp");
    let (uc, ub) =
        pattern_node_join("unresolved.cpp", &unresolved_src, true).expect("allow_errors");
    assert!(ub.is_empty(), "unresolved.cpp mismatches: {ub:?}");
    assert!(
        uc.exc_ule_failed_call >= 4,
        "expected failed-call exceptions in unresolved.cpp, got {}",
        uc.exc_ule_failed_call
    );
}

/// What [`verify_routes_and_bringers_in`] checked in one TU: the ADL sets,
/// the complete route sets, the rows requiring a route set (P), incomplete
/// namespace lookup route sets, and the violations.
struct RouteCheck {
    adl: usize,
    routes: usize,
    presence: usize,
    incomplete_namespace: Vec<String>,
    found_decl: usize,
    bad: Vec<String>,
}

/// [`verify_routes_and_bringers_in`] without a host (the x86-64
/// predefines, no system headers): `(adl, routes, violations)`.
fn verify_routes_and_bringers(path: &Path, src: &str) -> Option<(usize, usize, Vec<String>)> {
    verify_routes_and_bringers_in(path, src, None).map(|c| (c.adl, c.routes, c.bad))
}

/// A sabotage of the entries of one spelling, before they are checked.
#[derive(Clone, Copy)]
enum Forged<'a> {
    /// They have no routes.
    Unrouted(&'a str),
    /// They name no entity.
    Nameless(&'a str),
}

/// Verifies WP-3885 invariants A1, A2, C1, C3, and C4 on every `WrittenRef`,
/// `SpecRef`, `SubstRef`, and `TokenLessSelection` row of one TU, and the
/// presence invariant P (spec/ast.md §18.16.1, WP-3959): every row of an
/// unqualified function name, operator, or literal operator that selects
/// a non-member function has a route set (WP-3962), as does every
/// resolved namespace-qualified name (WP-4142) and unqualified namespace
/// name or namespace alias (WP-4163) and a non-function name reached
/// through a using-directive on a written row (WP-4536). Allocation and
/// deallocation lookups in `[expr.new]` and `[expr.delete]` are outside P.
/// `host`: parse with the host's libstdc++ (`-std=c++26`).
fn verify_routes_and_bringers_in(
    path: &Path,
    src: &str,
    host: Option<&Host>,
) -> Option<RouteCheck> {
    verify_routes_and_bringers_with(path, src, host, false, None)
}

#[allow(
    clippy::too_many_lines,
    reason = "checks all six route invariants across all four row tables"
)]
fn verify_routes_and_bringers_with(
    path: &Path,
    src: &str,
    host: Option<&Host>,
    allow_errors: bool,
    forged: Option<Forged>,
) -> Option<RouteCheck> {
    use kiln_ast::decl::DeclKind;
    use kiln_ast::written_refs::{
        AdlSet, QualLink, QualStep, REF_BUILTIN, REF_DEPENDENT, REF_MEMBER, REF_UNRESOLVED,
        RefLookup, RefRole, RefUdirPath, Route, RouteKind, RouteState, SPEC_BUILTIN,
        SUBST_DEPENDENT, TokenLessRole,
    };

    let sm = SourceManager::new();
    let name = path.to_string_lossy().into_owned();
    let main = sm.add_virtual(&name, src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let opts = ParseOptions { written_ref_keys: true, ..parse_options_of(src, host) };
    let pp = preprocessor_with_options(&sm, &engine, &interner, main, host, &opts);
    let target = host.map_or_else(|| Target::for_arch(Arch::X86_64), Host::target);
    let limits = ConstexprLimits::default();
    let (mut tu, _) = parse_preprocessed(pp, Arc::clone(&interner), &engine, target, &opts, limits);
    if !allow_errors && engine.error_count() > 0 {
        return None;
    }
    let mut nameless = Vec::new();
    if let Some(Forged::Unrouted(word) | Forged::Nameless(word)) = forged {
        let of_word = |r: &kiln_ast::written_refs::WrittenRef| sm.span_text(r.range) == Some(word);
        let ids: Vec<_> =
            tu.ast.written_refs.iter().filter(|(_, r)| of_word(r)).map(|(id, _)| id).collect();
        assert!(!ids.is_empty(), "no entry {word}");
        if matches!(forged, Some(Forged::Nameless(_))) {
            nameless = ids;
        } else {
            for id in ids {
                tu.ast.written_refs.clear_routes(id);
            }
        }
    }

    let ast = &tu.ast;
    let refs = &ast.written_refs;
    let mut bad = Vec::new();
    let mut adl_checked = 0usize;
    let mut route_checked = 0usize;

    let direct_owner = |d: kiln_ast::DeclId| -> Option<kiln_ast::DeclId> {
        let mut cur = ast.decls.get(d).ctx();
        for _ in 0..64 {
            let c = cur?;
            if ast.is_transparent(c) {
                cur = ast.decls.get(c).ctx();
                continue;
            }
            return Some(ast.primary_context(c));
        }
        None
    };

    let enclosing_ns = |d: kiln_ast::DeclId| -> Option<kiln_ast::DeclId> {
        let start = match ast.decls.get(d).kind() {
            DeclKind::CXXRecord
            | DeclKind::Enum
            | DeclKind::ClassTemplate
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization => ast.first(d),
            _ => d,
        };
        let mut cur = ast.decls.get(start).ctx();
        for _ in 0..64 {
            let c = cur?;
            let k = ast.decls.get(c).kind();
            if ast.is_transparent(c) || ast.is_anonymous_record(c) {
                cur = ast.decls.get(c).ctx();
                continue;
            }
            return matches!(k, DeclKind::Namespace | DeclKind::TranslationUnit)
                .then(|| ast.first(c));
        }
        None
    };

    let lexical_owner = |d: kiln_ast::DeclId| -> Option<kiln_ast::DeclId> {
        let mut cur = ast.decls.lexical_ctx(d).or_else(|| ast.decls.get(d).ctx());
        for _ in 0..64 {
            let c = cur?;
            if ast.is_transparent(c) {
                cur = ast.decls.lexical_ctx(c).or_else(|| ast.decls.get(c).ctx());
                continue;
            }
            return Some(ast.first(c));
        }
        None
    };

    let in_ns_inline_closure = |found_ns: kiln_ast::DeclId, target_ns: kiln_ast::DeclId| -> bool {
        let mut cur = ast.first(found_ns);
        let target = ast.first(target_ns);
        for _ in 0..64 {
            if cur == target {
                return true;
            }
            let Some(ns_data) = ast.decls.namespace(cur) else { break };
            if !ns_data.is_inline() {
                break;
            }
            // [namespace.def]/7: the enclosing namespace, past linkage
            // specifications and export blocks.
            let Some(parent) = ast.innermost_namespace(cur) else { break };
            cur = parent;
        }
        false
    };

    // A2: the inline-namespace closure of `b`'s innermost enclosing namespace.
    let bringer_ns_closure = |b: kiln_ast::DeclId| -> Vec<kiln_ast::DeclId> {
        let mut cur = ast.decls.get(b).ctx();
        let mut root = None;
        for _ in 0..64 {
            let Some(c) = cur else { break };
            if matches!(ast.decls.get(c).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
                root = Some(ast.first(c));
                break;
            }
            cur = ast.decls.get(c).ctx();
        }
        let Some(e) = root else { return Vec::new() };
        let mut set = vec![e];
        // Climb enclosing namespaces of inline namespaces.
        let mut up = e;
        for _ in 0..64 {
            let Some(ns_data) = ast.decls.namespace(up) else { break };
            if !ns_data.is_inline() {
                break;
            }
            // [namespace.def]/7: the enclosing namespace, past linkage
            // specifications and export blocks (as `AssocSet` does).
            let Some(p) = ast.innermost_namespace(up) else { break };
            if !set.contains(&p) {
                set.push(p);
            }
            up = p;
        }
        // Descend direct inline children transitively.
        let mut i = 0;
        while i < set.len() {
            let cur_ns = set[i];
            for &child in ast.lookup.inline_children(cur_ns) {
                let c = ast.first(child);
                if !set.contains(&c) {
                    set.push(c);
                }
            }
            i += 1;
        }
        set
    };

    let is_nonmember_fn = |entity: Option<kiln_ast::DeclId>| -> bool {
        let Some(e) = entity else { return false };
        if ast.decls.builtin_id(e).is_some() {
            return false;
        }
        let k = ast.decls.get(e).kind();
        if !(k.is_function() || k == DeclKind::FunctionTemplate)
            || matches!(
                k,
                DeclKind::CXXMethod
                    | DeclKind::CXXConstructor
                    | DeclKind::CXXDestructor
                    | DeclKind::CXXConversion
            )
        {
            return false;
        }
        !ast.decls.get(e).ctx().is_some_and(|c| {
            matches!(
                ast.decls.get(c).kind(),
                DeclKind::CXXRecord
                    | DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
            )
        })
    };

    let is_member_fn = |entity: Option<kiln_ast::DeclId>| -> bool {
        let Some(e) = entity else { return false };
        if ast.decls.builtin_id(e).is_some() {
            return false;
        }
        let k = ast.decls.get(e).kind();
        matches!(
            k,
            DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion
        ) || ((k.is_function() || k == DeclKind::FunctionTemplate)
            && ast.decls.get(e).ctx().is_some_and(|c| {
                matches!(
                    ast.decls.get(c).kind(),
                    DeclKind::CXXRecord
                        | DeclKind::ClassTemplateSpecialization
                        | DeclKind::ClassTemplatePartialSpecialization
                )
            }))
    };

    let is_namespace_name = |entity: Option<kiln_ast::DeclId>| {
        entity.is_some_and(|d| {
            matches!(ast.decls.get(d).kind(), DeclKind::Namespace | DeclKind::NamespaceAlias)
        })
    };

    let is_ns_anon_member = |entity: Option<kiln_ast::DeclId>| {
        entity.is_some_and(|d| {
            ast.decls.get(d).kind() == DeclKind::Field
                && ast.decls.get(d).ctx().is_some_and(|c| ast.is_anonymous_record(c))
                && enclosing_ns(d).is_some()
        })
    };

    let mut dep_member_locs: Vec<Loc> = Vec::new();
    for i in 1..=u32::try_from(ast.exprs.len()).unwrap_or(0) {
        let e = kiln_ast::ExprId::new(i);
        let n = ast.exprs.get(e);
        let base = match n.kind() {
            kiln_ast::expr::ExprKind::CXXDependentScopeMemberExpr => {
                kiln_ast::ExprId::try_new(n.a())
            }
            kiln_ast::expr::ExprKind::CXXPseudoDestructorExpr => {
                Some(ast.exprs.pseudo_destructor(e).0)
            }
            _ => None,
        };
        if let Some(base) = base
            && ast.types.is_dependent(ast.exprs.get(base).ty())
        {
            dep_member_locs.push(n.loc());
        }
    }
    dep_member_locs.sort_unstable();
    dep_member_locs.dedup();
    let mut qual_successors: Vec<Option<kiln_ast::written_refs::WrittenRefId>> =
        vec![None; refs.len()];
    for (id, row) in refs.iter() {
        if row.role == RefRole::Type && refs.tilde(id).is_some() {
            continue;
        }
        if let QualLink::Entry(q) = row.qualifier.link() {
            qual_successors[q.index()] = Some(id);
        }
    }

    let mut presence_checked = 0usize;
    let mut incomplete_namespace = Vec::new();
    // The name of a dependent namespace alias (`namespace A = [: R :];`): its
    // pattern entry has the block-scope route to the alias, but the entries
    // of its specializations name the namespace and have no route. Only
    // those are excused.
    let names_dependent_alias = |w: kiln_ast::written_refs::WrittenRefId| {
        let r = refs.get(w);
        r.role == RefRole::Nns
            && r.qualifier.link() == QualLink::None
            && r.flags & REF_DEPENDENT != 0
            && matches!(refs.routes(w), [rt]
                if matches!(rt.kind, RouteKind::Ordinary { udir: None, .. })
                    && ast.decls.get(rt.found).kind() == DeclKind::NamespaceAlias)
    };

    let mut check_presence = |label: &str,
                              w: kiln_ast::written_refs::WrittenRefId,
                              entity: Option<kiln_ast::DeclId>,
                              flags: u8,
                              how: RefLookup,
                              adl: Option<&AdlSet>,
                              class_lookup: bool,
                              ordinary_udir: bool,
                              state: RouteState| {
        let r = refs.get(w);
        // Allocation and deallocation keywords select functions through
        // [expr.new]/[expr.delete]. An explicit operator-function-id such
        // as `::operator new` has the Expr role.
        let allocation_syntax = r.role == RefRole::Operator
            && if let Some(e) = entity {
                ast.decls.get(e).name().as_operator().is_some_and(|o| {
                    use kiln_ast::names::OverloadedOperator as OO;
                    matches!(o, OO::New | OO::Delete | OO::ArrayNew | OO::ArrayDelete)
                })
            } else {
                sm.span_text(r.range)
                    .is_some_and(|text| text.starts_with("new") || text.starts_with("delete"))
            };
        let preceded_by_member_access = |loc: Loc| {
            let sp = sm.spelling_loc(loc);
            let Some((fid, off)) = sm.offset_of(sp) else { return false };
            let Some(prefix) = sm.text(fid).get(..off as usize) else { return false };
            let mut trimmed = prefix.trim_end();
            if let Some(before) = trimmed.strip_suffix("template")
                && !before
                    .as_bytes()
                    .last()
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                trimmed = before.trim_end();
            }
            trimmed.ends_with('.') || trimmed.ends_with("->")
        };
        // WP-5523: unrooted member-access qualifiers after `.` / `->` on a
        // type-dependent object (including namespace first components and
        // subsequent components rooted at them) stay `NotInScope`; concrete
        // objects and `::`-rooted qualifiers return `false` here and keep
        // invariant P.
        let rooted_at_dep_member_access = |start: kiln_ast::written_refs::WrittenRefId| {
            let mut cur = start;
            loop {
                let row = refs.get(cur);
                match row.qualifier.link() {
                    QualLink::None => {
                        if !matches!(row.role, RefRole::Nns | RefRole::Type)
                            || !preceded_by_member_access(row.range.lo)
                        {
                            return false;
                        }
                        break;
                    }
                    QualLink::Entry(q) if q.index() < cur.index() => cur = q,
                    QualLink::Global | QualLink::Specifier | QualLink::Entry(_) => return false,
                }
            }
            // The routes are recorded as the definition's (§18.16.9), also
            // for a member that is resolved: `u.N::B::m()` on an object
            // whose class no instantiation can change (WP-5792).
            if refs.def_only_routes(start).is_some() {
                return true;
            }
            if dep_member_locs.is_empty() {
                return false;
            }
            let mut term = start;
            while let Some(next) = qual_successors[term.index()] {
                term = next;
            }
            if dep_member_locs.binary_search(&refs.get(term).range.lo).is_ok() {
                return true;
            }
            let term_row = refs.get(term);
            // `F` of `t->N::F::~F()`: a type, or a qualifier component for a
            // template-id.
            if matches!(term_row.role, RefRole::Type | RefRole::Nns) && refs.tilde(term).is_none() {
                for (next_id, next) in refs.iter().skip(term.index() + 1) {
                    if next.enclosing != term_row.enclosing {
                        break;
                    }
                    if let Some(tilde) = refs.tilde(next_id)
                        && dep_member_locs.binary_search(&next.range.lo).is_ok()
                        && let Some(between) =
                            sm.span_text(kiln_source::Span::new(term_row.range.hi, tilde))
                        && between.trim_end().ends_with("::")
                    {
                        return true;
                    }
                }
            }
            false
        };
        let qualified = !class_lookup
            && !allocation_syntax
            && !rooted_at_dep_member_access(w)
            && r.flags & REF_MEMBER == 0
            && match r.qualifier.link() {
                QualLink::Global => true,
                QualLink::Entry(q) => refs.get(q).entity.is_some_and(|d| {
                    ast.decls.get(ast.resolve_alias(d)).kind() == DeclKind::Namespace
                }),
                QualLink::Specifier => refs.specifier_namespace(w).is_some(),
                QualLink::None => false,
            };
        let ordinary_namespace = !class_lookup
            && !rooted_at_dep_member_access(w)
            && r.flags & REF_MEMBER == 0
            && r.qualifier.link() == QualLink::None
            && is_namespace_name(entity);
        if (qualified || ordinary_namespace) && state == RouteState::Incomplete {
            let at = sm.line_col(sm.spelling_loc(r.range.lo)).map_or_else(
                || "unknown position".to_owned(),
                |lc| format!("{}:{}:{}", sm.file_name(lc.file), lc.line, lc.col),
            );
            let spelling = sm.span_text(r.range).unwrap_or("");
            incomplete_namespace.push(format!("{at}: {label} {:?} {spelling:?}", r.role));
        }

        let Some(e) = entity else {
            // WP-4730: presence invariant P on recorded failure rows
            // (`entity == None`, `REF_UNRESOLVED`, not dependent or builtin).
            if flags & REF_UNRESOLVED == 0
                || flags & (REF_DEPENDENT | SUBST_DEPENDENT | REF_BUILTIN | SPEC_BUILTIN) != 0
            {
                return;
            }
            let failed_oper =
                matches!(r.role, RefRole::Operator | RefRole::UdSuffix) && !allocation_syntax;
            let failed_unqual_call = r.role == RefRole::Expr
                && r.qualifier.link() == QualLink::None
                && r.flags & REF_MEMBER == 0
                && !class_lookup
                && (adl.is_some()
                    || matches!(how, RefLookup::Adl | RefLookup::Both)
                    || refs
                        .found_at_definition(w)
                        .is_some_and(|set| set.adl() || !set.dependent_base())
                    || refs.is_failed_unqual_member_call(w));
            if !failed_oper && !failed_unqual_call && !qualified {
                return;
            }
            presence_checked += 1;
            if state == RouteState::NotInScope {
                let what = if failed_oper {
                    "failed operator"
                } else if qualified {
                    "failed namespace-qualified reference"
                } else {
                    "failed unqualified/ADL call"
                };
                let at = sm
                    .line_col(r.range.lo)
                    .map(|x| format!("{}:{}", x.line, x.col))
                    .unwrap_or_default();
                let spelling = sm.span_text(r.range).unwrap_or("");
                bad.push(format!(
                    "{label}: P violated: {what} {spelling:?} ({:?} {:?}) at {at} has no route set",
                    r.role, how
                ));
            }
            return;
        };
        let oper = matches!(r.role, RefRole::Operator | RefRole::UdSuffix)
            && !allocation_syntax
            && is_nonmember_fn(entity);
        let unqual_member_call = r.role == RefRole::Expr
            && r.qualifier.link() == QualLink::None
            && r.flags & REF_MEMBER == 0
            && is_member_fn(entity);
        let name = r.role == RefRole::Expr
            && r.qualifier.link() == QualLink::None
            && r.flags & REF_MEMBER == 0
            && (is_nonmember_fn(entity) || is_ns_anon_member(entity));
        let is_plain_ns_nonfn = |r: &kiln_ast::written_refs::WrittenRef, e: kiln_ast::DeclId| {
            if !label.starts_with("entry#")
                || how != RefLookup::Unqualified
                || r.qualifier.link() != QualLink::None
                || r.flags & (REF_MEMBER | REF_BUILTIN | REF_DEPENDENT) != 0
                || ast.decls.builtin_id(e).is_some()
            {
                return false;
            }
            let target = r.found.unwrap_or(e);
            let key = ast.first(ast.strip_shadow(target));
            if ast.decls.get(target).name() == kiln_ast::names::DeclName::EMPTY
                || enclosing_ns(target).is_none()
                || enclosing_ns(key).is_none()
            {
                return false;
            }
            let key_kind = ast.decls.get(key).kind();
            if key_kind == DeclKind::ClassTemplate {
                for lexical in [false, true] {
                    let mut enc = r.enclosing;
                    for _ in 0..64 {
                        let Some(c) = enc else { break };
                        if ast
                            .partial_spec_info(c)
                            .is_some_and(|(_, info)| ast.first(info.template) == key)
                            || ast
                                .spec_info(c)
                                .is_some_and(|(_, info)| ast.first(info.template) == key)
                        {
                            return false;
                        }
                        enc =
                            if lexical { ast.decls.lexical_ctx(c) } else { ast.decls.get(c).ctx() };
                    }
                }
            }
            let covered = match r.role {
                RefRole::Type
                | RefRole::Nns
                | RefRole::Template
                | RefRole::Base
                | RefRole::Concept
                | RefRole::MemInit => matches!(
                    key_kind,
                    DeclKind::CXXRecord
                        | DeclKind::Enum
                        | DeclKind::Typedef
                        | DeclKind::TypeAlias
                        | DeclKind::ClassTemplate
                        | DeclKind::ClassTemplateSpecialization
                        | DeclKind::ClassTemplatePartialSpecialization
                        | DeclKind::TypeAliasTemplate
                        | DeclKind::VarTemplate
                        | DeclKind::Concept
                ),
                RefRole::Expr => matches!(
                    key_kind,
                    DeclKind::Var
                        | DeclKind::Binding
                        | DeclKind::VarTemplate
                        | DeclKind::VarTemplateSpecialization
                        | DeclKind::VarTemplatePartialSpecialization
                        | DeclKind::EnumConstant
                ),
                _ => false,
            };
            if !covered {
                return false;
            }
            if r.role == RefRole::Type && matches!(key_kind, DeclKind::CXXRecord | DeclKind::Enum) {
                let sp = sm.spelling_loc(r.range.lo);
                if let Some((fid, off)) = sm.offset_of(sp)
                    && let Some(prefix) = sm.text(fid).get(..off as usize)
                {
                    let trimmed = prefix.trim_end();
                    let kw = trimmed
                        .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .next()
                        .unwrap_or("");
                    if matches!(kw, "struct" | "class" | "union" | "enum") {
                        return false;
                    }
                }
            }
            if matches!(r.role, RefRole::Nns | RefRole::Type) {
                if r.role == RefRole::Type && refs.tilde(w).is_some() {
                    return false;
                }
                if preceded_by_member_access(r.range.lo) {
                    return false;
                }
            }
            true
        };
        let plain_ns_nonfn = is_plain_ns_nonfn(r, e);
        if !oper
            && !name
            && !unqual_member_call
            && !qualified
            && !ordinary_namespace
            && !ordinary_udir
            && !plain_ns_nonfn
        {
            return;
        }
        if state == RouteState::NotInScope && label.starts_with("spec#") && names_dependent_alias(w)
        {
            return;
        }
        presence_checked += 1;
        if state == RouteState::NotInScope {
            let what = if qualified {
                "namespace-qualified reference"
            } else if ordinary_namespace {
                "unqualified namespace reference"
            } else if unqual_member_call {
                "unqualified implicit-this member call"
            } else if name && is_ns_anon_member(entity) {
                "unqualified namespace anonymous-union member reference"
            } else if name {
                "unqualified function reference"
            } else if ordinary_udir {
                "unqualified reference through a using-directive"
            } else if plain_ns_nonfn {
                "unqualified namespace-scope non-function reference"
            } else {
                "operator"
            };
            let at = sm
                .line_col(r.range.lo)
                .map(|x| format!("{}:{}", x.line, x.col))
                .unwrap_or_default();
            let mut nm = String::new();
            kiln_ast::types::TypeNames::write_decl_name(ast, e, true, &mut nm);
            bad.push(format!(
                "{label}: P violated: {what} to {nm} ({:?} {:?}) at {at} has no route set",
                r.role, r.how
            ));
        }
    };
    for (id, r) in refs.iter() {
        let ordinary_udir =
            r.how == RefLookup::Unqualified && refs.ref_udir_path_status(id) != RefUdirPath::Absent;
        check_presence(
            &format!("entry#{id:?}"),
            id,
            r.entity,
            r.flags,
            r.how,
            refs.adl_set(id),
            false,
            ordinary_udir,
            refs.route_state(id),
        );
    }
    for (id, r) in refs.specs() {
        check_presence(
            &format!("spec#{id:?}"),
            r.entry,
            r.entity,
            r.flags,
            r.how,
            refs.spec_adl_set(r),
            r.naming_class.is_some(),
            false,
            refs.spec_route_state(r),
        );
    }
    for (kid, _) in refs.subst_keys() {
        for (i, r) in refs.subst_rows(kid).iter().enumerate() {
            if r.flags & SUBST_DEPENDENT == 0 {
                check_presence(
                    &format!("subst#{kid:?}[{i}]"),
                    r.entry,
                    r.entity,
                    r.flags,
                    r.how,
                    refs.subst_adl_set(r),
                    r.naming_class.is_some(),
                    false,
                    refs.subst_route_state(r),
                );
            }
        }
    }
    for (i, r) in refs.token_less_selections().enumerate() {
        if matches!(
            r.role,
            TokenLessRole::RangeBegin
                | TokenLessRole::RangeEnd
                | TokenLessRole::RangeNe
                | TokenLessRole::RangeInc
                | TokenLessRole::RangeDeref
                | TokenLessRole::Get
                | TokenLessRole::OperatorCoAwait
                | TokenLessRole::DefaultedCmpMember
        ) {
            presence_checked += 1;
            if refs.token_less_route_state(r) == RouteState::NotInScope {
                bad.push(format!(
                    "token_less[{i}]({:?}): P violated: in-scope token-less selection has no route set",
                    r.role
                ));
            }
        }
    }

    let member_owner_reachable = |class, found| {
        let Some(mut owner) = direct_owner(found) else { return false };
        while ast.is_anonymous_record(owner) {
            let Some(parent) = direct_owner(owner) else { return false };
            owner = parent;
        }
        let owner = ast.first(owner);
        let mut pending = vec![class];
        let mut visited = HashSet::new();
        while let Some(c) = pending.pop() {
            let c = ast.first(c);
            if c == owner {
                return true;
            }
            if visited.insert(c)
                && let Some(def) = ast.definition(c)
            {
                pending.extend(
                    ast.decls.bases(def, &ast.lists).filter_map(|b| ast.types.as_record(b.ty)),
                );
            }
        }
        false
    };

    let mut check_row = |label: &str,
                         entity: Option<kiln_ast::DeclId>,
                         failed: bool,
                         dependent: bool,
                         how: RefLookup,
                         has_class_specifier: bool,
                         member_key_row: bool,
                         adl: Option<&AdlSet>,
                         routes: &[Route],
                         complete: bool| {
        if let Some(set) = adl {
            adl_checked += 1;
            let n_ns = set.namespaces().len();
            if n_ns > 0 {
                // A1: every namespace in `adl_set.namespaces()` has >= 1 bringer.
                for (idx, &ns) in set.namespaces().iter().enumerate() {
                    let bringers = set.namespace_bringers(idx);
                    if bringers.is_empty() {
                        bad.push(format!("{label}: A1 violated: ns {ns:?} has no bringers"));
                    }
                    // A2: every bringer's inline-namespace closure contains `ns`.
                    for &b in bringers {
                        let closure = bringer_ns_closure(b);
                        if !closure.contains(&ns) {
                            bad.push(format!(
                                "{label}: A2 violated: bringer {b:?} closure {closure:?} lacks ns {ns:?}"
                            ));
                        }
                    }
                }
            }
        }
        if complete {
            route_checked += 1;
            let nonmember = is_nonmember_fn(entity);
            let namespace = is_namespace_name(entity);
            let anon_member = is_ns_anon_member(entity);
            // C1: ordinary paths can name non-member functions, namespaces
            // or namespace aliases (a dependent one with no entity yet), and
            // namespace-scope anonymous-union members.
            // A using-directive or using-declaration can bring in other
            // namespace-scope names. Qualified namespace and class Member
            // routes can name types, variables, or an overload set without a
            // selection yet. On member Alias/DefaultArg keys, replayed
            // enclosing-class bindings also carry Member routes for
            // class-qualified lookups (WP-4657/WP-4659) and for unqualified
            // lookups through an enclosing specialization's UsingShadow
            // (WP-4767), including member-function selections.
            let has_member = routes.iter().any(|r| matches!(r.kind, RouteKind::Member { .. }));
            let unqual_member_key_shadow = member_key_row
                && how == RefLookup::Unqualified
                && has_member
                && routes.iter().all(|r| matches!(r.kind, RouteKind::Member { .. }))
                && routes.iter().any(|r| ast.decls.get(r.found).kind() == DeclKind::UsingShadow);
            if has_member && !has_class_specifier && !unqual_member_key_shadow {
                bad.push(format!(
                    "{label}: C1 violated: Member routes {routes:?} without class specifier outside an unqualified member-key UsingShadow replay (how={how:?}, member_key_row={member_key_row})"
                ));
            }
            let qualified = routes.iter().any(|r| matches!(r.kind, RouteKind::Qualified { .. }))
                || (has_member && (has_class_specifier || unqual_member_key_shadow));
            let dependent_alias = entity.is_none()
                && dependent
                && !routes.is_empty()
                && routes.iter().all(|rt| {
                    matches!(rt.kind, RouteKind::Ordinary { .. })
                        && ast.decls.get(rt.found).kind() == DeclKind::NamespaceAlias
                });
            // An enumerator of a scoped enumeration, or of one in a class, is
            // not a namespace member: ordinary lookup finds it only through a
            // using-declaration or using-enum-declaration, so every route
            // must be such a shadow of it (WP-5587).
            let shadowed_enumerator = entity.is_some_and(|e| {
                ast.decls.get(e).kind() == DeclKind::EnumConstant
                    && routes.iter().all(|r| {
                        ast.shadow_using(r.found).is_some() && ast.strip_shadow(r.found) == e
                    })
            });
            let ordinary_using = how == RefLookup::Unqualified
                && (entity.and_then(enclosing_ns).is_some() || shadowed_enumerator)
                && routes.iter().all(|r| matches!(r.kind, RouteKind::Ordinary { .. }))
                && routes.iter().any(|r| {
                    matches!(r.kind, RouteKind::Ordinary { udir: Some(_), .. })
                        || ast.shadow_using(r.found).is_some()
                });
            let ordinary_plain_ns_nonfn = how == RefLookup::Unqualified
                && entity.and_then(enclosing_ns).is_some()
                && routes.iter().all(|rt| matches!(rt.kind, RouteKind::Ordinary { .. }))
                && entity.is_some_and(|e| {
                    matches!(
                        ast.decls.get(ast.first(ast.strip_shadow(e))).kind(),
                        DeclKind::CXXRecord
                            | DeclKind::Enum
                            | DeclKind::Typedef
                            | DeclKind::TypeAlias
                            | DeclKind::ClassTemplate
                            | DeclKind::ClassTemplateSpecialization
                            | DeclKind::ClassTemplatePartialSpecialization
                            | DeclKind::TypeAliasTemplate
                            | DeclKind::VarTemplate
                            | DeclKind::VarTemplateSpecialization
                            | DeclKind::VarTemplatePartialSpecialization
                            | DeclKind::Concept
                            | DeclKind::Var
                            | DeclKind::Binding
                            | DeclKind::EnumConstant
                    )
                });
            if (nonmember || namespace || anon_member) && routes.is_empty() {
                bad.push(format!(
                    "{label}: C1 violated: non-member function, namespace, or anonymous-union member {entity:?} has empty complete routes"
                ));
            }
            if !nonmember
                && !namespace
                && !anon_member
                && !qualified
                && !ordinary_using
                && !ordinary_plain_ns_nonfn
                && !dependent_alias
                && !failed
                && !routes.is_empty()
            {
                bad.push(format!(
                    "{label}: C1 violated: non-function, non-namespace {entity:?} ({how:?}) has routes {routes:?}"
                ));
            }
            // C3: `how` agrees with presence of Ordinary vs ADL routes.
            if nonmember {
                let has_ord = routes.iter().any(|r| matches!(r.kind, RouteKind::Ordinary { .. }));
                let has_adl = routes.iter().any(|r| {
                    matches!(r.kind, RouteKind::AdlNamespace { .. } | RouteKind::AdlFriend { .. })
                });
                match how {
                    RefLookup::Adl => {
                        if has_ord || !has_adl {
                            bad.push(format!(
                                "{label}: C3 violated: how=Adl with ord={has_ord} adl={has_adl}"
                            ));
                        }
                    }
                    RefLookup::Both => {
                        if !has_ord || !has_adl {
                            bad.push(format!(
                                "{label}: C3 violated: how=Both with ord={has_ord} adl={has_adl}"
                            ));
                        }
                    }
                    RefLookup::Unqualified => {
                        if !has_ord || has_adl {
                            bad.push(format!("{label}: C3 violated: how=Unqualified with ord={has_ord} adl={has_adl}"));
                        }
                    }
                    _ => {}
                }
            }
        }
        // C4: every route reaches the actual lookup table of its raw result.
        for rt in routes {
            match rt.kind {
                RouteKind::AdlNamespace { ns } => {
                    if !adl.is_some_and(|s| s.namespaces().contains(&ns)) {
                        bad.push(format!(
                            "{label}: C4 violated: AdlNamespace {ns:?} not in adl_set"
                        ));
                    }
                    if enclosing_ns(rt.found) != Some(ns) {
                        bad.push(format!(
                            "{label}: C4 violated: found {:?} enclosing_ns={:?} != {ns:?}",
                            rt.found,
                            enclosing_ns(rt.found)
                        ));
                    }
                }
                RouteKind::AdlFriend { class } => {
                    if !adl.is_some_and(|s| s.classes().contains(&class)) {
                        bad.push(format!(
                            "{label}: C4 violated: AdlFriend {class:?} not in adl_set"
                        ));
                    }
                }
                RouteKind::Qualified { ns, .. } => {
                    if !matches!(
                        ast.decls.get(ns).kind(),
                        DeclKind::Namespace | DeclKind::TranslationUnit
                    ) {
                        bad.push(format!(
                            "{label}: C4 violated: Qualified start {ns:?} is not a namespace"
                        ));
                    }
                    let terminal = ast.qual_steps(rt).iter().try_fold(ns, |current, step| {
                        let (from, to) = match *step {
                            QualStep::Udir(dir) => ast.using_directive_scopes(dir)?,
                            QualStep::Inline(child) => {
                                if !ast.is_inline_namespace(child) {
                                    return None;
                                }
                                let parent = ast.decls.get(child).ctx()?;
                                (ast.primary_context(parent), ast.primary_context(child))
                            }
                            QualStep::AnonRecord(rec) => {
                                if !ast.is_anonymous_record(rec) {
                                    return None;
                                }
                                let parent = ast.redecl_context(ast.decls.get(rec).ctx()?);
                                (ast.primary_context(parent), ast.primary_context(rec))
                            }
                        };
                        (from == current).then_some(to)
                    });
                    let found_owner = direct_owner(rt.found);
                    if terminal.is_none() || terminal != found_owner {
                        bad.push(format!(
                            "{label}: C4 violated: Qualified {ns:?} path {:?} reaches {terminal:?} but found {:?} belongs to {found_owner:?}",
                            ast.qual_steps(rt),
                            rt.found
                        ));
                    }
                }
                RouteKind::Member { class } => {
                    if !kiln_ast::assoc::is_class_kind(ast.decls.get(class).kind())
                        || ast.first(class) != class
                        || !member_owner_reachable(class, rt.found)
                    {
                        bad.push(format!(
                            "{label}: C4 violated: Member start {class:?} cannot reach the owner of {:?}",
                            rt.found
                        ));
                    }
                }
                RouteKind::Ordinary { scope, udir, .. } => {
                    let scope_kind = ast.decls.get(scope).kind();
                    let walk_tail = |start: kiln_ast::DeclId, tail: &[QualStep]| {
                        tail.iter().try_fold(ast.primary_context(start), |current, step| {
                            let (from, to) = match *step {
                                QualStep::Udir(_) => return None,
                                QualStep::Inline(child) => {
                                    if !ast.is_inline_namespace(child) {
                                        return None;
                                    }
                                    let parent = ast.decls.get(child).ctx()?;
                                    (ast.primary_context(parent), ast.primary_context(child))
                                }
                                QualStep::AnonRecord(rec) => {
                                    if !ast.is_anonymous_record(rec) {
                                        return None;
                                    }
                                    let parent = ast.redecl_context(ast.decls.get(rec).ctx()?);
                                    (ast.primary_context(parent), ast.primary_context(rec))
                                }
                            };
                            (from == current).then_some(to)
                        })
                    };
                    if udir.is_some() {
                        // WP-3961: every directive of the path is one, each
                        // earlier one nominates the namespace holding the
                        // next (up to inline namespaces), and the last
                        // nominates the namespace holding `found`.
                        let dirs = refs.route_udirs(rt);
                        let steps = ast.qual_steps(rt).iter().filter_map(|s| match *s {
                            QualStep::Udir(dir) => Some(dir),
                            QualStep::Inline(_) | QualStep::AnonRecord(_) => None,
                        });
                        if !dirs.iter().copied().eq(steps) {
                            bad.push(format!(
                                "{label}: C4 violated: Ordinary namespace steps do not preserve the directive path"
                            ));
                        }
                        for &u in dirs {
                            if ast.decls.get(u).kind() != DeclKind::UsingDirective {
                                bad.push(format!(
                                    "{label}: C4 violated: Ordinary udir {u:?} is not a UsingDirective"
                                ));
                            }
                        }
                        for w in dirs.windows(2) {
                            match (ast.using_target(w[0]), enclosing_ns(w[1])) {
                                (Some(nom), Some(holder)) if in_ns_inline_closure(holder, nom) => {}
                                (nom, holder) => bad.push(format!(
                                    "{label}: C4 violated: udir chain step {:?} nominates {nom:?} but the next directive {:?} is in {holder:?}",
                                    w[0], w[1]
                                )),
                            }
                        }
                        let Some(&u) = dirs.last() else {
                            bad.push(format!("{label}: C4 violated: empty udir path"));
                            continue;
                        };
                        if !matches!(scope_kind, DeclKind::Namespace | DeclKind::TranslationUnit) {
                            bad.push(format!(
                                "{label}: C4 violated: Ordinary udir route has non-namespace scope {scope:?} ({scope_kind:?})"
                            ));
                        }
                        match (ast.using_target(u), enclosing_ns(rt.found)) {
                            (Some(nom), Some(fns)) if in_ns_inline_closure(fns, nom) => {
                                let all_steps = ast.qual_steps(rt);
                                let last_udir = all_steps
                                    .iter()
                                    .rposition(|s| matches!(s, QualStep::Udir(_)));
                                let tail = last_udir.map_or(all_steps, |i| &all_steps[i + 1..]);
                                if walk_tail(nom, tail) != direct_owner(rt.found) {
                                    bad.push(format!(
                                        "{label}: C4 violated: Ordinary udir tail {tail:?} from {nom:?} does not reach {:?}",
                                        direct_owner(rt.found)
                                    ));
                                }
                            }
                            (nom, fns) => bad.push(format!(
                                "{label}: C4 violated: Ordinary udir {u:?} nominates {nom:?} but found {:?} enclosing_ns={fns:?}",
                                rt.found
                            )),
                        }
                    } else if matches!(scope_kind, DeclKind::Namespace | DeclKind::TranslationUnit)
                    {
                        if let Some(lex) = ast.decls.lexical_ctx(rt.found)
                            && ast.decls.get(lex).kind().is_function()
                        {
                            bad.push(format!(
                                "{label}: C4 violated: block-local found {:?} reported with namespace scope {scope:?}",
                                rt.found
                            ));
                        }
                        match enclosing_ns(rt.found) {
                            Some(fns) if in_ns_inline_closure(fns, scope) => {
                                if walk_tail(scope, ast.qual_steps(rt)) != direct_owner(rt.found) {
                                    bad.push(format!(
                                        "{label}: C4 violated: Ordinary steps {:?} from {scope:?} do not reach {:?}",
                                        ast.qual_steps(rt),
                                        direct_owner(rt.found)
                                    ));
                                }
                            }
                            fns => bad.push(format!(
                                "{label}: C4 violated: Ordinary ns scope {scope:?} does not enclose found {:?} (enclosing_ns={fns:?})",
                                rt.found
                            )),
                        }
                    } else if scope_kind.is_function() {
                        let lex = lexical_owner(rt.found);
                        if lex != Some(ast.first(scope)) {
                            bad.push(format!(
                                "{label}: C4 violated: Ordinary block scope {scope:?} != lexical_owner({:?})={lex:?}",
                                rt.found
                            ));
                        }
                    } else {
                        bad.push(format!(
                            "{label}: C4 violated: Ordinary route has unexpected scope {scope:?} ({scope_kind:?})"
                        ));
                    }
                }
            }
        }
    };

    for (id, r) in refs.iter() {
        check_row(
            &format!("entry#{id:?}"),
            r.entity.filter(|_| !nameless.contains(&id)),
            r.entity.is_none() && r.flags & REF_UNRESOLVED != 0,
            r.flags & REF_DEPENDENT != 0,
            r.how,
            r.qualifier.link() != QualLink::None
                || r.flags & REF_MEMBER != 0
                || matches!(r.role, RefRole::Member | RefRole::MemInit),
            false,
            refs.adl_set(id),
            refs.routes(id),
            refs.routes_complete(id),
        );
    }
    for (id, r) in refs.specs() {
        check_row(
            &format!("spec#{id:?}"),
            r.entity,
            r.entity.is_none() && r.flags & REF_UNRESOLVED != 0,
            false,
            r.how,
            r.naming_class.is_some(),
            false,
            refs.spec_adl_set(r),
            refs.spec_routes(r),
            refs.spec_routes_complete(r),
        );
    }
    for (kid, key) in refs.subst_keys() {
        let member_key = matches!(
            key.kind,
            kiln_ast::written_refs::SubstKind::Alias
                | kiln_ast::written_refs::SubstKind::DefaultArg
        );
        for (i, r) in refs.subst_rows(kid).iter().enumerate() {
            if r.flags & SUBST_DEPENDENT != 0 {
                continue;
            }
            check_row(
                &format!("subst#{kid:?}[{i}]"),
                r.entity,
                r.entity.is_none() && r.flags & REF_UNRESOLVED != 0,
                false,
                r.how,
                r.naming_class.is_some(),
                member_key,
                refs.subst_adl_set(r),
                refs.subst_routes(r),
                refs.subst_routes_complete(r),
            );
        }
    }
    for (i, r) in refs.token_less_selections().enumerate() {
        check_row(
            &format!("token_less[{i}]({:?})", r.role),
            r.entity,
            r.is_dependent(),
            r.is_dependent(),
            r.how,
            false,
            false,
            refs.token_less_adl_set(r),
            refs.token_less_routes(r),
            refs.token_less_routes_complete(r),
        );
    }

    let mut found_decl_checked = 0usize;
    // WP-4083 invariant (spec/ast.md §18.12.3, §18.16.4): every FoundDecl
    // records `decl == first(strip_shadow(found))`, and whenever both a
    // definition-time FoundDecl and an Ordinary Route exist (either on the
    // pattern's cached ordinary routes or on a specialization/substitution
    // row), `FoundDecl.found` agrees with `Route.found` (exact equality when
    // one visible declaration is reached, membership when multiple scopes
    // expose distinct redeclarations of the same entity).
    for &(id, _) in refs.found_rows() {
        let Some(set) = refs.found_at_definition(id) else { continue };
        for fd in set.decls {
            let want_decl = ast.first(ast.strip_shadow(fd.found));
            if fd.decl != want_decl {
                bad.push(format!(
                    "entry#{id:?}: FoundDecl.decl {:?} != first(strip_shadow(found {:?})) = {want_decl:?}",
                    fd.decl, fd.found
                ));
            }
            if let Some(ord_routes) = refs.pattern_ord_routes(id, fd.decl) {
                found_decl_checked += 1;
                let ord_founds: Vec<_> = ord_routes
                    .iter()
                    .filter(|rt| matches!(rt.kind, RouteKind::Ordinary { .. }))
                    .map(|rt| rt.found)
                    .collect();
                if ord_founds.is_empty() || !ord_founds.contains(&fd.found) {
                    bad.push(format!(
                        "entry#{id:?}: FoundDecl.found {:?} disagrees with pattern_ord_routes {ord_founds:?} (decl={:?})",
                        fd.found, fd.decl
                    ));
                }
            }
        }
    }
    let mut check_row_found_agrees =
        |label: &str,
         entry: kiln_ast::written_refs::WrittenRefId,
         routes: &[Route],
         search: Option<&kiln_ast::written_refs::OperSearch>| {
            if let Some(set) = refs.found_at_definition(entry)
                && !set.dependent_base()
                && !set.unresolved_using()
            {
                let mut ord_keys: Vec<kiln_ast::DeclId> = Vec::new();
                for rt in routes {
                    if matches!(rt.kind, RouteKind::Ordinary { .. }) {
                        let key = ast.first(ast.strip_shadow(rt.found));
                        if !ord_keys.contains(&key) {
                            ord_keys.push(key);
                        }
                    }
                }
                for key in ord_keys {
                    let ord_founds: Vec<_> = routes
                        .iter()
                        .filter(|rt| {
                            matches!(rt.kind, RouteKind::Ordinary { .. })
                                && ast.first(ast.strip_shadow(rt.found)) == key
                        })
                        .map(|rt| rt.found)
                        .collect();
                    let matching: Vec<_> = set.decls.iter().filter(|fd| fd.decl == key).collect();
                    found_decl_checked += 1;
                    if matching.is_empty() {
                        bad.push(format!(
                        "{label}: Ordinary route for {key:?} ({ord_founds:?}) has no matching FoundDecl in found_at_definition"
                    ));
                    } else {
                        for fd in matching {
                            if !ord_founds.contains(&fd.found) {
                                bad.push(format!(
                                "{label}: FoundDecl.found {:?} != Ordinary Route.found {ord_founds:?} (decl={key:?})",
                                fd.found
                            ));
                            }
                        }
                    }
                }
            }
            if let Some(s) = search {
                let mut adl_keys: Vec<kiln_ast::DeclId> = Vec::new();
                for rt in routes {
                    if matches!(
                        rt.kind,
                        RouteKind::AdlNamespace { .. } | RouteKind::AdlFriend { .. }
                    ) {
                        let key = ast.first(ast.strip_shadow(rt.found));
                        if !adl_keys.contains(&key) {
                            adl_keys.push(key);
                        }
                    }
                }
                for key in adl_keys {
                    let adl_founds: Vec<_> = routes
                        .iter()
                        .filter(|rt| {
                            matches!(
                                rt.kind,
                                RouteKind::AdlNamespace { .. } | RouteKind::AdlFriend { .. }
                            ) && ast.first(ast.strip_shadow(rt.found)) == key
                        })
                        .map(|rt| rt.found)
                        .collect();
                    for fs in s.adl.into_iter().flatten() {
                        for fd in refs.found_set(fs).decls {
                            if fd.decl == key {
                                found_decl_checked += 1;
                                if !adl_founds.contains(&fd.found) {
                                    bad.push(format!(
                                    "{label}: OperSearch ADL FoundDecl.found {:?} != ADL Route.found {adl_founds:?} (decl={key:?})",
                                    fd.found
                                ));
                                }
                            }
                        }
                    }
                }
            }
        };
    for (id, _) in refs.iter() {
        check_row_found_agrees(&format!("entry#{id:?}"), id, refs.routes(id), refs.search(id));
    }
    for (id, r) in refs.specs() {
        check_row_found_agrees(
            &format!("spec#{id:?}"),
            r.entry,
            refs.spec_routes(r),
            refs.spec_search(id),
        );
    }
    for (kid, _) in refs.subst_keys() {
        for (i, r) in refs.subst_rows(kid).iter().enumerate() {
            if r.flags & SUBST_DEPENDENT == 0 {
                check_row_found_agrees(
                    &format!("subst#{kid:?}[{i}]"),
                    r.entry,
                    refs.subst_routes(r),
                    None,
                );
            }
        }
    }

    Some(RouteCheck {
        adl: adl_checked,
        routes: route_checked,
        presence: presence_checked,
        incomplete_namespace,
        found_decl: found_decl_checked,
        bad,
    })
}

/// WP-3885 invariant check (A1, A2, C1, C3, C4) over the written-reference
/// corpus and the pinned conformance directories.
#[test]
fn routes_and_bringers_satisfy_invariants() {
    let mut dirs = vec!["written_refs"];
    dirs.extend_from_slice(REFLECTION);
    dirs.extend_from_slice(PINNED);
    let mut total_tus = 0usize;
    let mut total_adl = 0usize;
    let mut total_routes = 0usize;
    let mut total_presence = 0usize;
    let mut total_found_decl = 0usize;
    let mut bad = Vec::new();
    for d in dirs {
        let dir = conformance().join(d);
        let files = cpp_files(&dir);
        let base = dir.clone();
        let (tus, adl, rts, presence, fd, b) = std::thread::Builder::new()
            .stack_size(1 << 30)
            .spawn(move || {
                let (mut tus, mut adl, mut rts, mut presence, mut fd) = (0, 0, 0, 0, 0);
                let mut b = Vec::new();
                for f in &files {
                    let Ok(src) = std::fs::read_to_string(f) else { continue };
                    let shown = f.strip_prefix(&base).unwrap_or(f).display().to_string();
                    let Ok(r) =
                        std::panic::catch_unwind(|| verify_routes_and_bringers_in(f, &src, None))
                    else {
                        b.push(format!("{shown}: panic"));
                        continue;
                    };
                    let Some(c) = r else { continue };
                    tus += 1;
                    adl += c.adl;
                    rts += c.routes;
                    presence += c.presence;
                    fd += c.found_decl;
                    for e in c.bad {
                        b.push(format!("{shown}: {e}"));
                    }
                }
                (tus, adl, rts, presence, fd, b)
            })
            .expect("spawn")
            .join()
            .expect("join");
        total_tus += tus;
        total_adl += adl;
        total_routes += rts;
        total_presence += presence;
        total_found_decl += fd;
        for e in b {
            bad.push(format!("{d}/{e}"));
        }
    }
    eprintln!(
        "WP-3885/WP-4083 invariants: {total_tus} TUs | {total_adl} ADL sets | {total_routes} complete route sets | {total_presence} rows checked for route presence | {total_found_decl} FoundDecl/Route pairs | {} violations",
        bad.len()
    );
    assert!(
        total_adl > 500 && total_routes > 1000 && total_presence > 1000 && total_found_decl > 500,
        "too few rows checked ({total_adl}, {total_routes}, {total_presence}, {total_found_decl})"
    );
    assert!(
        bad.is_empty(),
        "{} WP-3885/WP-4083 invariant violations:\n{}",
        bad.len(),
        bad.join("\n")
    );
}

/// P checks the two namespace splices, the qualified using-directive and
/// the two operands `^^legacy` (13:22 and 14:19, WP-5560).
#[test]
fn route_presence_checks_reflected_namespace_specifiers() {
    let src = include_str!("../../../tests/conformance/basic.splice/qualified-route-splice.cpp");
    let c = verify_routes_and_bringers_in(Path::new("qualified-route-splice.cpp"), src, None)
        .expect("the reflection fixture compiles");
    assert_eq!(c.presence, 7);
    assert!(c.incomplete_namespace.is_empty(), "{}", c.incomplete_namespace.join("\n"));
    assert!(c.bad.is_empty(), "{}", c.bad.join("\n"));
}

/// The per-specialization entries of a dependent namespace alias have no
/// route, and P excuses them because the pattern's entry has the route to
/// the alias. Without that route they are reported, and so is a namespace
/// name of any other form. C1 lets the pattern's entry have routes without
/// an entity because it is dependent: a plain alias's entry is reported
/// when it names nothing.
#[test]
fn a_dependent_namespace_alias_is_excused_only_by_its_patterns_route() {
    let check = |src: &str, forged| {
        verify_routes_and_bringers_with(Path::new("alias.cpp"), src, None, false, forged)
            .expect("the program compiles")
            .bad
    };
    let alias = "//@ args: -std=c++26 -freflection
namespace A { inline constexpr int g = 1; } namespace B { inline constexpr int g = 2; }
template<decltype(^^::) R> int f() { namespace Alias = [: R :]; return Alias::g; }
int x = f<^^A>() + f<^^B>();
";
    assert_eq!(check(alias, None), [""; 0]);
    let bad = check(alias, Some(Forged::Unrouted("Alias")));
    let of_spec =
        |b: &&String| b.contains("spec#") && b.contains("unqualified namespace reference");
    assert_eq!(bad.iter().filter(of_spec).count(), 2, "{bad:#?}");
    let plain = "namespace A { inline constexpr int g = 1; } namespace Alias = A;
template<class T> int f(T) { return Alias::g; }
int x = f(1);
";
    assert_eq!(check(plain, None), [""; 0]);
    assert!(!check(plain, Some(Forged::Unrouted("Alias"))).is_empty());

    assert_eq!(check(alias, Some(Forged::Nameless("Alias"))), [""; 0]);
    let named = "namespace A { inline constexpr int g = 1; } namespace Alias = A;
int x = Alias::g;
";
    assert_eq!(check(named, None), [""; 0]);
    let bad = check(named, Some(Forged::Nameless("Alias")));
    assert_eq!(bad.iter().filter(|b| b.contains("C1 violated")).count(), 1, "{bad:#?}");
}

/// The route invariants (A1, A2, C1, C3, C4 and the presence invariant P,
/// spec/ast.md §18.16.1, WP-3959) over a TU parsed with the host's
/// libstdc++: `<bits/stdc++.h>`, or the source in `KILN_REFS_TU`.
#[test]
#[ignore = "parses <bits/stdc++.h> in-process (about a minute in a debug build)"]
fn routes_and_bringers_satisfy_invariants_in_the_standard_library() {
    let Some(host) = Host::new("routes_and_bringers_satisfy_invariants_in_the_standard_library")
    else {
        return;
    };
    let src = std::env::var("KILN_REFS_TU").unwrap_or_else(|_| "#include <bits/stdc++.h>\n".into());
    let worker = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || verify_routes_and_bringers_in(Path::new("stdcxx.cpp"), &src, Some(&host)));
    let c = worker.expect("a thread").join().expect("no panic").expect("the TU has no errors");
    eprintln!(
        "route invariants: {} ADL sets | {} complete route sets | {} rows checked for route presence | {} FoundDecl/Route pairs | {} incomplete namespace lookup rows | {} violations",
        c.adl,
        c.routes,
        c.presence,
        c.found_decl,
        c.incomplete_namespace.len(),
        c.bad.len()
    );
    assert!(c.bad.is_empty(), "{} violations:\n{}", c.bad.len(), c.bad.join("\n"));
    assert!(
        c.incomplete_namespace.is_empty(),
        "incomplete namespace lookup rows:\n{}",
        c.incomplete_namespace.join("\n")
    );
}

/// The presence invariant P (spec/ast.md §18.16.1, WP-3959) on
/// `tests/conformance/written_refs/Inputs/wp3959-kd1.h` and its uses: an
/// instantiated unqualified call whose constexpr winner's definition is
/// instantiated while the call is built keeps its route set (and the other
/// route invariants hold).
#[test]
fn routes_survive_a_nested_constexpr_instantiation() {
    let hdr = conformance().join("written_refs/Inputs/wp3959-kd1.h");
    let mut src = std::fs::read_to_string(hdr).expect("the corpus header");
    src.push_str(
        "int run() {
  ext::A<int> v{{0, 1}};
  ext::B<int> w{{0, 1}};
  int s = *legacy::adl_detail::begin_impl(v) + *legacy::adl_detail::begin_impl(w);
  s += legacy::adl_detail::Holder<ext::A<int>>::first(v);
  s += legacy::adl_detail::via_lambda(v);
  s += legacy::adl_detail::last(v);
  s += plain::adl_only(v);
  return s + in_prefix();
}
",
    );
    let worker = std::thread::Builder::new()
        .stack_size(1 << 30)
        .spawn(move || verify_routes_and_bringers_in(Path::new("kd1.cpp"), &src, None));
    let c = worker.expect("a thread").join().expect("no panic").expect("compiles without errors");
    // begin_impl (trailing and body, three specializations), Holder,
    // the generic lambda, last and adl_only.
    assert!(c.presence >= 10, "too few function rows checked ({})", c.presence);
    assert!(c.bad.is_empty(), "invariant violations:\n{}", c.bad.join("\n"));
}

/// WP-3885 invariants (including C4 for block-scope `Ordinary` routes and
/// cross-namespace `extern "C"` redeclarations) on a self-contained TU.
#[test]
fn routes_and_bringers_block_scope_and_extern_c_invariants() {
    let src = "\
namespace W { int w(int x) { return x; } }
int ext_w(int);
void g1() { using W::w; w(1); }
struct S {
  S() { using W::w; w(1); }
  ~S() { using W::w; w(1); }
  void m() { using W::w; w(1); }
};
namespace N { void g5() { using W::w; w(1); } }
void blk_ext() { int ext_w(int); ext_w(1); }
void blk_nested() {
  using W::w;
  auto lam_own = []() { using W::w; w(1); };
  auto lam_out = []() { w(1); };
  auto glam = [](auto x) { using W::w; w(x); };
  struct Local {
    void m() { using W::w; w(1); }
    void m_out() { w(1); }
  };
  lam_own(); lam_out(); glam(1); Local{}.m(); Local{}.m_out();
}
template <class T> void ft(T x) { using W::w; w(1); w(x); }
void use_ft() { ft(1); }
namespace A { struct T {}; }
namespace B { extern \"C\" int cf(A::T); }
namespace A { extern \"C\" int cf(T); }
int extc_x = cf(A::T{});
";
    let (adl, rts, bad) = verify_routes_and_bringers(Path::new("block_and_extc.cpp"), src)
        .expect("source must compile without errors");
    assert!(adl >= 1 && rts >= 15, "too few rows checked ({adl}, {rts})");
    assert!(bad.is_empty(), "invariant violations:\n{}", bad.join("\n"));
}

/// WP-4083 invariant (`FoundDecl.found == Route.found` where both exist) on a
/// self-contained TU exercising reopened namespaces, overload sets, function
/// templates, template-ids, operators (including `OperSearch::adl`), non-call
/// `&f`, block-scope `extern`, cross-namespace `extern "C"`, using-shadows, and
/// templates defined between namespace openings.
#[test]
fn found_decl_matches_route_found_on_redeclarations() {
    let src = "\
namespace N {
  void f(int);
  void f(double);
  void solo(int);
  template <class U> void ft(U);
  struct Box { int x; };
  int operator+(Box, Box);
  bool operator==(Box, Box);
}
namespace N {
  void f(int) {}
  void f(double) {}
  void solo(int) {}
  template <class U> void ft(U) {}
  int operator+(Box a, Box b) { return a.x + b.x; }
  bool operator==(Box a, Box b) { return a.x == b.x; }
}
namespace Mid {
  struct Tag {};
  void mf(Tag);
}
using namespace Mid;
template <class T> void between(T x) { mf(x); }
namespace Mid { void mf(Tag) {} }
namespace Sh {
  using N::f;
  using N::ft;
  template <class T> void via_shadow(T t) {
    f(t);
    ft(t);
    ft<T>(t);
  }
}
namespace ExtA { extern \"C\" void cf(int); }
namespace ExtB {
  extern \"C\" void cf(int);
  template <class T> void call_cf(T x) { cf(x); }
}
void blk(int);
void blk(double);
template <class T> void call_blk(T x) {
  void blk(int);
  void blk(double);
  blk(x);
}
using namespace N;
template <class T> void use_redecl(T t) {
  f(t);
  (f)(t);
  solo(t);
  ft(t);
  ft<T>(t);
  void (*p)(T) = &f; (void)p;
}
template <class T> void use_ops(T t, Box b) {
  (void)(t + b);
  (void)(t == b);
}
void run() {
  N::Box b{1};
  use_redecl(1);
  use_ops(b, b);
  between(Mid::Tag{});
  Sh::via_shadow(1);
  ExtB::call_cf(1);
  call_blk(1);
}
";
    let c = verify_routes_and_bringers_in(Path::new("wp4083_redecl.cpp"), src, None)
        .expect("source must compile without errors");
    assert!(c.found_decl >= 20, "too few FoundDecl/Route pairs checked ({})", c.found_decl);
    assert!(c.bad.is_empty(), "WP-4083 invariant violations:\n{}", c.bad.join("\n"));
}

/// WP-4730: invariant P covers failed unqualified implicit-`this` member
/// calls on both non-template entry rows and class-template specialization
/// rows, without false-positiving on non-call unresolved `Expr` rows or
/// explicit/qualified member calls.
#[test]
fn invariant_p_covers_failed_implicit_this_member_calls() {
    let src = "\
struct B { int g(char); int g(short); };
struct M : B {
  int f(char);
  int f(short);
  void t(int* p) {
    f(p);
    (f)(p);
    this->f(p);
    B::g(p);
    f;
    unknown_var;
  }
};
template<class T> struct MT {
  int f(char);
  int f(short);
  void t(T* p) { f(p); }
};
template struct MT<int>;
struct E {
  int f(char);
  int f(short);
  void t(int* p) {
    f(undeclared_x);
    f(p, undeclared_x);
    f(undeclared_x + 1);
    f((undeclared_x));
  }
};
";
    let c = verify_routes_and_bringers_with(
        Path::new("wp4730_implicit_member_fail.cpp"),
        src,
        None,
        true,
        None,
    )
    .expect("verification result");
    assert!(c.bad.is_empty(), "invariant P violations:\n{}", c.bad.join("\n"));
    // Entry rows for `f(p)` and `(f)(p)` in `M::t` plus spec row for `f(p)` in `MT<int>::t`.
    assert!(c.presence >= 3, "expected >= 3 presence checks, got {}", c.presence);
}

/// WP-4767 (spec/ast.md §18.16.4 C1): replayed enclosing-class bindings on
/// member `Alias` and `DefaultArg` keys carry `RouteKind::Member` routes both
/// for class-qualified lookups (`T::V`, WP-4657/WP-4659) and for unqualified
/// lookups through an enclosing specialization's `UsingShadow` (including
/// single/overloaded member functions, mixed own overloads, and enumerators).
#[test]
fn invariant_c1_covers_replayed_member_key_member_routes() {
    let src = "\
struct Base {
  enum { V = 6 };
  static constexpr int fn(int a) { return a + 1; }
  static constexpr int fn2(int) { return 1; }
  static constexpr int fn2(double) { return 2; }
};
template<class, int> struct P {};
template<class T> struct O2 : T {
  using T::fn;
  template<class U> using I = P<U, fn(1)>;
  template<class U, int N = fn(1) + (int)sizeof(U)> struct D {};
};
template<class T> struct O3 : T {
  using T::fn2;
  template<class U> using I = P<U, fn2(1)>;
  template<class U, int N = fn2(1) + (int)sizeof(U)> struct D {};
};
template<class T> struct O4 : T {
  using T::fn;
  static constexpr int fn(double) { return 9; }
  template<class U> using I = P<U, fn(1)>;
  template<class U, int N = fn(1) + (int)sizeof(U)> struct D {};
};
template<class T> struct O5 : T {
  using T::V;
  template<class U> using I = P<U, (int)V>;
  template<class U, int N = (int)V + (int)sizeof(U)> struct D {};
};
template<class T> struct O6 {
  template<class U> using I = P<U, (int)T::V>;
  template<class U, int N = (int)T::V + (int)sizeof(U)> struct D {};
};
O2<Base>::I<int> a2; O2<Base>::D<int> d2;
O3<Base>::I<int> a3; O3<Base>::D<int> d3;
O4<Base>::I<int> a4; O4<Base>::D<int> d4;
O5<Base>::I<int> a5; O5<Base>::D<int> d5;
O6<Base>::I<int> a6; O6<Base>::D<int> d6;
";
    let c = verify_routes_and_bringers_in(Path::new("wp4767_c1_member_keys.cpp"), src, None)
        .expect("source must compile without errors");
    assert!(c.bad.is_empty(), "WP-4767 C1 invariant violations:\n{}", c.bad.join("\n"));
    assert!(c.routes >= 10, "expected >= 10 route checks, got {}", c.routes);
}

/// WP-4789: invariant P covers successful unqualified implicit-`this` member
/// calls across non-template entry rows, class-template specialization rows,
/// member function templates, lambdas capturing `this`, `Satisfaction` key
/// rows, and dependent-base fail-closed rows, with zero C1/P violations.
#[test]
fn invariant_p_covers_successful_implicit_this_member_calls() {
    let src = "\
struct Empty {};
struct Base {
  int f(char);
  int f(short);
  int g(int);
};
struct M {
  int f(char);
  int f(short);
  template<class U> int mt(U);
  void t() { f((char)0); f((short)0); mt(0); mt<int>(0); this->f((char)0); M::f((char)0); }
};
template<class T> struct MT {
  int f(char);
  int f(short);
  template<class U> int mt(U);
  void t(T* p) {
    f((char)0);
    f((short)0);
    mt(0);
    mt<int>(0);
    [this] { f((char)0); }();
  }
  template<class U> int req_ok(U x) requires requires { f(x); } { return 1; }
  void use() { (void)req_ok((char)0); }
};
template<class T> struct DOvl : Base, T {
  void m() { f((char)0); g(0); }
};
template<class T> struct DUsing : T {
  using T::f;
  using T::g;
  void m() { f((char)0); g(0); }
};
template struct MT<int>;
template struct DOvl<Empty>;
template struct DUsing<Base>;
";
    let c = verify_routes_and_bringers_in(Path::new("wp4789_implicit_member_ok.cpp"), src, None)
        .expect("source must compile without errors");
    assert!(c.bad.is_empty(), "WP-4789 invariant violations:\n{}", c.bad.join("\n"));
    assert!(c.presence >= 14, "expected >= 14 presence checks, got {}", c.presence);
}

/// WP-4795 (`[basic.lookup.unqual]`, `[class.member.lookup]`; spec/ast.md
/// §18.16.1): row-derived invariant P covers static-member calls, non-call
/// static-member references (`&s`, `s`), C++23 explicit-object member calls,
/// and unqualified member-function rows in TUs with errors without false
/// positives.
#[test]
fn wp4795_invariant_p_covers_static_noncall_and_error_tu_member_fns() {
    let ok_src = "\
struct M {
  static int s(int);
  static int s(char*);
  static int u(int);
  int eo(this M&);
  void t() {
    s(0);
    int (*p)(int) = &s;
    int (*q)(char*) = s;
    auto r = &u;
    int (*w)(int) = u;
    eo();
    (void)p; (void)q; (void)r; (void)w;
  }
};
template<class T> struct TM {
  static int s(T);
  void t() {
    s(T{});
    int (*p)(T) = &s;
    (void)p;
  }
};
template struct TM<int>;
";
    let c = verify_routes_and_bringers_in(Path::new("wp4795_static_ok.cpp"), ok_src, None)
        .expect("source must compile without errors");
    assert!(c.bad.is_empty(), "WP-4795 valid TU invariant violations:\n{}", c.bad.join("\n"));
    assert!(c.presence >= 8, "expected >= 8 presence checks, got {}", c.presence);

    let err_src = "\
struct M {
  static int s(int);
  static int s(char*);
  void f(int);
  void t() {
    s(0);
    f(0);
    auto p = &f;
    auto q = f;
    int bad = undefined_ident;
    (void)p; (void)q; (void)bad;
  }
};
";
    let c_err = verify_routes_and_bringers_with(
        Path::new("wp4795_error_tu.cpp"),
        err_src,
        None,
        true,
        None,
    )
    .expect("error TU should still parse");
    assert!(
        c_err.bad.is_empty(),
        "WP-4795 error TU invariant violations:\n{}",
        c_err.bad.join("\n")
    );
    assert!(
        c_err.presence >= 4,
        "expected >= 4 presence checks in error TU, got {}",
        c_err.presence
    );
}

/// The spelling records of substitution keys (spec/ast.md §18.14.13,
/// WP-5118) of a TU that includes the host's libstdc++ `<variant>` and
/// instantiates `std::visit`, at clang compat 19 and 22: every key's items
/// cover each of its converted arguments (a pack's elements each), no key
/// whose site converts a template-id is left unrecorded, and
/// `__visit_result_t`'s keys spell their arguments and their root's
/// `decltype` types, at compat 19 too, where the definition-time key's
/// root holds the `decltype` only canonically and the written form comes
/// from the default argument key it delegates to (`__get_t`'s).
#[test]
fn variant_visit_keys_are_spelled() {
    use kiln_ast::types::ArgView;
    use kiln_ast::written_refs::{CanonicalOnly, Spelling, SpellingSite};

    if Host::new("variant_visit_keys_are_spelled").is_none() {
        return;
    }
    let src = "#include <variant>\n\
               struct V { int operator()(int) const; int operator()(double) const; };\n\
               int f(std::variant<int, double> &v) { return std::visit(V{}, v); }\n";
    for compat in [19, 22] {
        let worker = std::thread::Builder::new().stack_size(1 << 30).spawn(move || {
            let host = Host::new("variant_visit_keys_are_spelled").expect("the host's headers");
            let sm = SourceManager::new();
            let main = sm.add_virtual("visit.cpp", src.to_owned()).expect("location space");
            let interner = Arc::new(Interner::new());
            let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
            let opts = ParseOptions {
                written_ref_keys: true,
                clang_compat: compat,
                ..parse_options(Some(&host))
            };
            let pp = preprocessor_with_options(&sm, &engine, &interner, main, Some(&host), &opts);
            let limits = ConstexprLimits::default();
            let (tu, _) = parse_preprocessed(
                pp,
                Arc::clone(&interner),
                &engine,
                host.target(),
                &opts,
                limits,
            );
            assert_eq!(engine.error_count(), 0, "compat {compat}: the TU compiles");
            let ast = &tu.ast;
            let refs = &ast.written_refs;
            let mut bad = Vec::new();
            let (mut visit_keys, mut visit_root_written) = (0, 0);
            for (id, k) in refs.subst_keys() {
                let mut name = String::new();
                kiln_ast::types::TypeNames::write_decl_name(ast, k.template, true, &mut name);
                let items = refs.subst_spellings(ast, id);
                let positions: usize = ast
                    .types
                    .args(k.args)
                    .iter()
                    .map(|a| match a.view() {
                        ArgView::Pack(l) => ast.types.args(l).len(),
                        _ => 1,
                    })
                    .sum();
                let args = items.iter().filter(|(s, _)| matches!(s, SpellingSite::Arg { .. }));
                if args.clone().count() != positions {
                    bad.push(format!("{name}: {positions} positions, {} items", args.count()));
                    continue;
                }
                for (site, s) in &items {
                    if *s == Spelling::CanonicalOnly(CanonicalOnly::NotRecorded) {
                        bad.push(format!("{name}: {site:?} not recorded"));
                    }
                }
                if !name.ends_with("__visit_result_t") {
                    continue;
                }
                visit_keys += 1;
                for (site, s) in &items {
                    match (site, s) {
                        (SpellingSite::Arg { .. }, Spelling::Written(_) | Spelling::Formed(_)) => {}
                        (SpellingSite::Decltype { .. }, Spelling::Written(_)) => {
                            visit_root_written += 1;
                        }
                        _ => bad.push(format!("{name}: {site:?} {s:?}")),
                    }
                }
            }
            assert!(bad.is_empty(), "compat {compat}:\n{}", bad.join("\n"));
            assert!(visit_keys >= 2, "compat {compat}: {visit_keys} __visit_result_t keys");
            assert!(
                visit_root_written > 0,
                "compat {compat}: the definition-time root's decltype is written"
            );
        });
        worker.expect("a thread").join().expect("no panic");
    }
}

#[test]
fn wp5523_invariant_p_covers_concrete_member_access_qualifiers() {
    // Invariant P must remain enforced for namespace qualifiers after `.` / `->`
    // on concrete objects and current-instantiation objects without dependent
    // bases (only dependent member-access qualifiers are exempted).
    let src = "\
namespace N { struct B { int m() { return 1; } }; }
struct S : N::B {};
int concrete(S* q) { return q->N::B::m(); }
template<class T> struct NDB : N::B {
  int h() { return this->N::B::m(); }
};
int main() { S s; NDB<int> n; return concrete(&s) + n.h(); }
";
    let (checked, _bringers, errs) =
        verify_routes_and_bringers(Path::new("wp5523_concrete_inv_p.cpp"), src)
            .expect("unit compiles");
    assert!(checked > 0, "must check presence on concrete member-access qualifiers");
    assert!(errs.is_empty(), "invariant P violations:\n{}", errs.join("\n"));
}
