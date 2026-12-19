//! The per-site tables of a unit cut short (spec/parse.md §2.9,
//! spec/driver.md "Front-end library entry", WP-5444): every table the
//! library entry hands out holds only the rows recorded before the first
//! fatal error, while every diagnostic was still delivered. The rows
//! recorded after it (a class body left open whose member bodies, default
//! arguments, default member initializers and noexcept-specifications are
//! replayed, the end actions of the constructs open at the fatal error,
//! the tokens already read ahead) are dropped, in every table; a unit
//! processed to its end keeps every row, byte for byte.
#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::ops::Range;
use std::path::Path;

use kiln_ast::Ast;
use kiln_ast::dump::AstNames;
use kiln_ast::ids::DeclId;
use kiln_diag::{DiagId, SharedBuffer};
use kiln_driver::front_end::{
    CutCause, CutPoint, FrontEnd, FrontEndOptions, FrontEndReport, Physical, run_front_end,
};
use kiln_driver::{Io, SharedWriter, run_as};
use kiln_source::{Loc, SourceManager};

/// A fresh temporary directory, removed when dropped.
struct Scratch(scratch::ScratchDir);

impl Scratch {
    fn new(name: &str) -> Scratch {
        Scratch(scratch::scratch(name))
    }

    fn write(&self, name: &str, bytes: &str) -> String {
        let p = self.0.join(name);
        std::fs::write(&p, bytes).unwrap();
        p.to_str().unwrap().to_owned()
    }
}

/// One row of one table: the table, the file and byte offset of the
/// row's site (its expansion site), and a label.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Site {
    table: &'static str,
    file: String,
    offset: u32,
    label: String,
}

/// What the closure reads of every table the entry hands out.
#[derive(Debug, Default)]
struct Tables {
    sites: Vec<Site>,
    /// Each table's dump or debug text, by table.
    texts: Vec<(&'static str, String)>,
    /// The names of the declarations with an answer in the answer log, and
    /// whether that answer holds a layout.
    answers: Vec<(String, bool)>,
    /// The ambient log's per-declaration entries beyond the declaration
    /// named `local_in_body`, when it exists (none: `None`).
    ambient_past_local: Option<bool>,
    /// The names of the entities with an odr-use row (the table's own
    /// rows: its query answers `unknown` for every entity of a unit with
    /// errors).
    odr_rows: Vec<String>,
    /// The `#pragma weak` targets of the ordered-pragma log.
    weak: Vec<String>,
    /// The inclusion directives of the preprocessing record, by the name
    /// written, and the header names of the lookup log.
    includes: Vec<String>,
    lookups: Vec<String>,
}

impl Tables {
    fn text(&self, table: &str) -> &str {
        self.texts.iter().find(|(t, _)| *t == table).map_or("", |(_, s)| s.as_str())
    }

    /// The sites of every table in `file` within `range`.
    fn within(&self, file: &str, range: Range<u32>) -> Vec<&Site> {
        self.sites.iter().filter(|s| s.file == file && range.contains(&s.offset)).collect()
    }

    /// Whether `table` has a site in `file` within `range`.
    fn has(&self, table: &str, file: &str, range: Range<u32>) -> bool {
        self.within(file, range).iter().any(|s| s.table == table)
    }

    /// Whether the declaration-extent table has a row of a declaration
    /// whose qualified name ends in `name`.
    fn has_extent(&self, name: &str) -> bool {
        self.sites.iter().any(|s| s.table == "extents" && last(&s.label) == name)
    }

    /// Whether the written-reference table has a row spelling `name` in
    /// `file`.
    fn has_ref(&self, file: &str, name: &str) -> bool {
        self.sites.iter().any(|s| s.table == "refs" && s.file == file && s.label == name)
    }
}

/// The file and offset of `loc`'s expansion site.
fn place(sm: &SourceManager, loc: Loc) -> Option<(String, u32)> {
    let (f, o) = sm.offset_of(sm.expansion_loc(loc))?;
    Some((sm.file_name(f).to_owned(), o))
}

/// The qualified name of `d`.
fn name_of(ast: &Ast, d: DeclId) -> String {
    let mut s = String::new();
    AstNames::new(ast).write_qualified_name(d, &mut s);
    s
}

/// The last component of a qualified name.
fn last(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

/// Reads every table of `fe`.
fn tables(fe: &FrontEnd<'_, '_>) -> Tables {
    let (ast, sm) = (fe.ast, fe.sm);
    let mut t = Tables::default();
    let mut add = |table: &'static str, loc: Loc, label: String| {
        if let Some((file, offset)) = place(sm, loc) {
            t.sites.push(Site { table, file, offset, label });
        }
    };
    for (_, r) in ast.written_refs.iter() {
        add("refs", r.range.lo, sm.span_text(r.range).unwrap_or_default().to_owned());
    }
    for (d, e) in ast.decl_extents.iter() {
        let lo = if e.full.lo.is_valid() { e.full.lo } else { e.name.lo };
        add("extents", lo, name_of(ast, d));
    }
    for d in ast.decls.ids() {
        if let Some(m) = ast.clause_extents.mem_inits(ast, d) {
            add("clauses", m.colon, format!("mem-inits {}", name_of(ast, d)));
        }
        if let Some(b) = ast.clause_extents.bases(ast, d) {
            add("clauses", b.colon, format!("bases {}", name_of(ast, d)));
        }
    }
    for (loc, b) in ast.builtin_literals.iter() {
        add("builtins", loc, format!("{b:?}"));
    }
    for &loc in &ast.split_greaters {
        add("splits", loc, String::new());
    }
    for &loc in &ast.non_gluing_rparens {
        add("rparens", loc, String::new());
    }
    for r in fe.pos_reads {
        add("pos_reads", r.loc, format!("{:?}", r.channel));
    }
    for &(loc, f) in &fe.ambient_log.decl_mutations {
        add("ambient", loc, format!("{f:?}"));
    }
    for p in fe.ordered_pragmas {
        add("ordered", p.loc, p.targets.join(","));
    }
    t.sites.sort_by(|a, b| (a.table, &a.file, a.offset).cmp(&(b.table, &b.file, b.offset)));
    t.texts = vec![
        ("refs", ast.written_refs.dump(ast, sm, fe.main_file)),
        ("extents", ast.decl_extents.dump(ast, sm, fe.main_file)),
        ("fn_names", ast.fn_names.dump(ast, sm, fe.main_file)),
        ("odr", kiln_ast::odr_uses::dump(ast, sm, fe.main_file)),
    ];
    t.answers =
        fe.answers.by_decl.iter().map(|(&d, a)| (name_of(ast, d), a.layout_digest != 0)).collect();
    let local = ast.decls.ids().find(|&d| last(&name_of(ast, d)) == "local_in_body");
    t.ambient_past_local = local.map(|d| fe.ambient_log.primary_snaps.len() > d.index() as usize);
    let odr = format!("{:?}", ast.odr_uses);
    t.odr_rows = ast
        .decls
        .ids()
        .filter(|d| odr.contains(&format!("{d:?}: Row")))
        .map(|d| name_of(ast, d))
        .collect();
    t.weak = fe.ordered_pragmas.iter().flat_map(|p| p.targets.iter().cloned()).collect();
    if let Some(rec) = fe.pp.record() {
        t.includes = rec.incs().iter().map(|i| i.written.to_string()).collect();
    }
    if let Some(l) = fe.lookups {
        t.lookups = l.lookups.iter().map(|x| x.name.clone()).collect();
    }
    t
}

/// The options with every table on and `limit` as the error limit.
fn options(limit: Option<u32>) -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.written_refs = true;
    o.written_ref_keys = true;
    o.written_ref_marks = true;
    o.decl_extents = true;
    o.clause_extents = true;
    o.fn_names = true;
    o.odr_uses = true;
    o.builtin_literals = true;
    o.token_table = true;
    o.pp_record = true;
    o.record_lookups = true;
    o.error_limit = limit;
    o
}

/// Runs `main` (`-std=c++26 -fsyntax-only`) with every table on.
fn run(main: &str, limit: Option<u32>) -> FrontEndReport<Tables> {
    run_cl(&[main], limit)
}

/// Runs `cl` (after `-std=c++26 -fsyntax-only`) with every table on.
fn run_cl(cl: &[&str], limit: Option<u32>) -> FrontEndReport<Tables> {
    let mut words = vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()];
    words.extend(cl.iter().map(|&w| w.to_owned()));
    run_front_end("kiln++", &words, options(limit), tables).unwrap()
}

/// The range of `needle` in `text` (its first occurrence).
fn span(text: &str, needle: &str) -> Range<u32> {
    let at = text.find(needle).unwrap_or_else(|| panic!("{needle:?} not in the text"));
    u32::try_from(at).unwrap()..u32::try_from(at + needle.len()).unwrap()
}

/// The offset of `needle` in `text`.
fn offset(text: &str, needle: &str) -> u32 {
    span(text, needle).start
}

/// A class left open at the cut: its member bodies, default argument,
/// default member initializer, noexcept-specification and
/// ctor-initializer come before the cut in the text, but they are parsed
/// when the class is complete, after the fatal error. `CUT` is replaced
/// by what stops the unit.
const OPEN_CLASS: &str = "\
int g_v = 1;
int odr_body_v = 2;
template <class T> struct A { T t; };
struct Other { int a, b; };
#pragma weak g_v
struct Late : Other {
  int nsdmi_m = sizeof(Other) + g_v;
  void body_fn() {
    if (g_v) {}
    A<A<int>> split_x;
    int local_in_body = odr_body_v + __LINE__;
    const char *fn = __func__;
    static_assert(__builtin_LINE() > 0);
    static_assert(sizeof(Other) == 8);
  }
  void defarg_fn(int p = g_v);
  void noexcept_fn() noexcept(noexcept(g_v));
  Late() : Other{}, nsdmi_m(g_v) {}
CUT  int after_m = g_v;
};
";

/// The late-parsed regions of [`OPEN_CLASS`].
const LATE: [&str; 5] = [
    "sizeof(Other) + g_v;",
    "{\n    if (g_v) {}\n    A<A<int>> split_x;\n    int local_in_body = odr_body_v + __LINE__;\n    \
     const char *fn = __func__;\n    static_assert(__builtin_LINE() > 0);\n    \
     static_assert(sizeof(Other) == 8);\n  }",
    "= g_v);",
    "noexcept(noexcept(g_v));",
    ": Other{}, nsdmi_m(g_v) {}",
];

/// The tables that record something in [`LATE`] when the class completes.
const LATE_TABLES: [&str; 6] = ["refs", "clauses", "builtins", "splits", "rparens", "pos_reads"];

/// Checks the cut [`OPEN_CLASS`] unit `r` (`main` holds `text`).
fn check_open_class(r: &FrontEndReport<Tables>, main: &str, text: &str) {
    let t = r.value.as_ref().unwrap();
    for late in LATE {
        let within = t.within(main, span(text, late));
        assert!(within.is_empty(), "rows in {late:?}: {within:#?}");
    }
    // The member declarations ended before the cut keep their rows; the
    // class, open at the fatal error, has none, though its end action
    // completed one.
    for m in ["Late::nsdmi_m", "Late::body_fn", "Late::defarg_fn", "Late::noexcept_fn"] {
        assert!(t.sites.iter().any(|s| s.table == "extents" && s.label == m), "{m}: {t:#?}");
    }
    assert!(!t.sites.iter().any(|s| s.table == "extents" && s.label == "Late"), "{t:#?}");
    assert!(t.has("clauses", main, span(text, ": Other {")), "the base clause");
    // Nothing of the class's completion.
    assert!(!t.text("fn_names").contains("body_fn"), "{}", t.text("fn_names"));
    assert!(!t.odr_rows.iter().any(|n| n == "odr_body_v"), "{:?}", t.odr_rows);
    assert!(!t.answers.iter().any(|(n, layout)| n.starts_with("Late") && *layout), "{t:#?}");
    assert_eq!(t.ambient_past_local, Some(false), "the local of the replayed body");
    // Nothing after the cut either.
    assert!(t.within(main, offset(text, "  int after_m")..u32::MAX).is_empty(), "{t:#?}");
    // The rows before the class are kept.
    assert!(t.has_ref(main, "Other"), "{t:#?}");
    assert_eq!(t.weak, ["g_v"]);
}

/// The twin of the cut units: the class completes, and every late region
/// has rows in the tables the checks above find empty, so they see rows
/// where there are some.
#[test]
fn open_class_twin_complete_has_the_late_rows() {
    let s = Scratch::new("cut-rows-class-twin");
    let text = OPEN_CLASS.replace("CUT", "");
    let main = s.write("main.cpp", &text);
    let r = run(&main, None);
    assert!(r.unit_end.is_complete(), "{:?}", r.unit_end);
    let t = r.value.as_ref().unwrap();
    for table in LATE_TABLES {
        assert!(LATE.iter().any(|late| t.has(table, &main, span(&text, late))), "{table}: {t:#?}");
    }
    for late in LATE {
        assert!(t.has("refs", &main, span(&text, late)), "{late:?}: {t:#?}");
    }
    assert!(t.sites.iter().any(|s| s.table == "extents" && s.label == "Late"));
    assert!(t.text("fn_names").contains("body_fn"));
    assert!(t.odr_rows.iter().any(|n| n == "odr_body_v"), "{:?}", t.odr_rows);
    assert!(t.answers.iter().any(|(n, layout)| n.starts_with("Late") && *layout), "{t:#?}");
    assert_eq!(t.ambient_past_local, Some(true));
}

/// The error limit reached inside the class (two unknown type names with
/// a limit of one): the record says so, and the late regions and the
/// class have no row in any table.
#[test]
fn error_limit_in_an_open_class_drops_its_late_rows() {
    let s = Scratch::new("cut-rows-class-limit");
    let text = OPEN_CLASS.replace("CUT", "  gone_t1 bad1;\n  gone_t2 bad2;\n");
    let main = s.write("main.cpp", &text);
    let r = run(&main, Some(1));
    let c = r.unit_end.cut_short().unwrap();
    assert_eq!(c.cause, CutCause::ErrorLimit { error: DiagId::sema_unknown_typename });
    check_open_class(&r, &main, &text);
}

/// A fatal preprocessor error inside the class (an `#include` not found):
/// the same.
#[test]
fn fatal_include_in_an_open_class_drops_its_late_rows() {
    let s = Scratch::new("cut-rows-class-fatal");
    let text = OPEN_CLASS.replace("CUT", "#include \"nope.h\"\n");
    let main = s.write("main.cpp", &text);
    let r = run(&main, None);
    let c = r.unit_end.cut_short().unwrap();
    assert_eq!(c.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    check_open_class(&r, &main, &text);
}

/// A function body open at the fatal error: its end action completes the
/// function's extent row and records its local's, after the fatal error;
/// neither is kept, while the statements before the cut keep theirs.
#[test]
fn construct_open_at_the_cut_records_nothing_at_its_end() {
    let s = Scratch::new("cut-rows-open-fn");
    let text =
        "int g_v = 1;\nint f() {\n  int kept_l = g_v;\n  gone_1;\n  gone_2;\n  return g_v;\n}\n";
    let main = s.write("main.cpp", text);
    let r = run(&main, Some(1));
    let c = r.unit_end.cut_short().unwrap();
    assert_eq!(c.cause, CutCause::ErrorLimit { error: DiagId::sema_undeclared_var_use });
    let t = r.value.unwrap();
    assert!(t.has_ref(&main, "g_v"), "{t:#?}");
    assert!(t.has_extent("kept_l"), "{t:#?}");
    assert!(!t.has_extent("f"), "{t:#?}");
    assert!(t.within(&main, offset(text, "  return")..u32::MAX).is_empty(), "{t:#?}");
}

/// (i) The cut inside an included header: the includer's rows before the
/// `#include` and the header's before the cut are kept; the header's
/// after it and the includer's after the `#include` are not.
#[test]
fn cut_inside_a_header_keeps_the_rows_before_it_in_both_files() {
    for (cut, limit) in [("#include \"nope.h\"\n", None), ("gone_1 h_e1;\ngone_2 h_e2;\n", Some(1))]
    {
        let s = Scratch::new("cut-rows-header");
        let h_text = format!("int h_v = g_v;\n{cut}int h_after = g_v;\n");
        let h = s.write("h.h", &h_text);
        let text = "int g_v = 1;\nint before_v = g_v;\n#include \"h.h\"\nint after_v = g_v;\n";
        let main = s.write("main.cpp", text);
        let r = run(&main, limit);
        assert!(r.unit_end.cut_short().is_some(), "{:?}", r.unit_end);
        let t = r.value.unwrap();
        assert!(t.has("refs", &main, span(text, "int before_v = g_v")), "{t:#?}");
        assert!(t.has("refs", &h, span(&h_text, "int h_v = g_v")), "{t:#?}");
        assert!(t.within(&h, offset(&h_text, "int h_after")..u32::MAX).is_empty(), "{t:#?}");
        assert!(t.within(&main, offset(text, "int after_v")..u32::MAX).is_empty(), "{t:#?}");
    }
}

/// (ii) The cut in the includer after a header entered a second time:
/// both entries' rows are kept (no position orders them against the cut,
/// their recording does), the includer's after the cut are not.
#[test]
fn cut_after_a_header_entered_twice_keeps_both_entries() {
    let s = Scratch::new("cut-rows-twice");
    let h = s.write("h.h", "  g_v++;\n");
    let text = "int g_v = 1;\nvoid f() {\n#include \"h.h\"\n  int mid_l = g_v;\n#include \"h.h\"\n  \
                int late_l = g_v;\n  gone_1;\n  gone_2;\n  int after_l = g_v;\n}\n";
    let main = s.write("main.cpp", text);
    let r = run(&main, Some(1));
    assert!(r.unit_end.cut_short().is_some());
    let t = r.value.unwrap();
    let in_h = t.sites.iter().filter(|s| s.table == "refs" && s.file == h).count();
    assert_eq!(in_h, 2, "{t:#?}");
    assert!(t.has("refs", &main, span(text, "int late_l = g_v")), "{t:#?}");
    assert!(t.within(&main, offset(text, "  int after_l")..u32::MAX).is_empty(), "{t:#?}");
}

/// (iii) Read ahead before the fatal error, parsed after it: the
/// statement `T(x)` is a declaration or an expression; deciding reads the
/// tokens after `)`, and reading on raises the fatal error. The rows of
/// that statement are recorded after it, so they go, though their sites
/// come before the cut.
#[test]
fn rows_of_tokens_read_ahead_of_the_cut_are_dropped() {
    let s = Scratch::new("cut-rows-lookahead");
    let text = "struct T { T(int); };\nint x_v = 1;\nvoid f() {\n  T(x_v);\n  T(x_v)\n\
                #include \"nope.h\"\n  ;\n}\n";
    let main = s.write("main.cpp", text);
    let r = run(&main, None);
    let c = r.unit_end.cut_short().unwrap();
    assert_eq!(c.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    let t = r.value.unwrap();
    assert!(t.has("refs", &main, span(text, "  T(x_v);")), "the first statement: {t:#?}");
    let second = offset(text, "  T(x_v)\n");
    assert!(t.within(&main, second..u32::MAX).is_empty(), "{t:#?}");
}

/// The one preprocessor exception: the item that raised a fatal error
/// finishes, so the `#include` that is not found has its inclusion row
/// and its lookup, while the ordered pragma just before it, handled by
/// the parser after the fatal error, has no row.
#[test]
fn the_item_that_raised_the_fatal_keeps_its_preprocessor_rows() {
    let s = Scratch::new("cut-rows-pp-item");
    let text = "int w_a = 1;\nint w_b = 2;\n#pragma weak w_a\nint keep_v = w_a;\n\
                #pragma weak w_b\n#include \"nope.h\"\nint after_v = w_b;\n";
    let main = s.write("main.cpp", text);
    let r = run(&main, None);
    let t = r.value.unwrap();
    assert!(t.includes.iter().any(|n| n == "\"nope.h\""), "{:?}", t.includes);
    assert!(t.lookups.iter().any(|n| n == "nope.h"), "{:?}", t.lookups);
    assert_eq!(t.weak, ["w_a"]);
    assert!(t.has_ref(&main, "w_a"));
    assert!(!t.has_ref(&main, "w_b"));
}

/// Self-contained inputs that run to their end, with and without errors.
const COMPLETE: [(&str, &str); 4] = [
    (
        "classes.cpp",
        "struct B { virtual ~B(); int b = 1; };\nstruct D : B {\n  int m = sizeof(B);\n  \
         D() : B(), m(2) {}\n  int f(int x = 3) noexcept(noexcept(x)) { return __LINE__ + x; }\n  \
         const char *n() { return __func__; }\n};\n#pragma weak g\nint g;\nint h = D().f();\n",
    ),
    (
        "templates.cpp",
        "template <class T> struct V { T t; template <class U> U get() const { return U(t); } };\n\
         template <class T> T twice(T x) { if (x) {} return x + x; }\nV<V<int>> vv;\n\
         int a = twice(2) + vv.t.get<int>();\nauto l = [](auto y) { return twice(y); };\n\
         int b = l(3);\n",
    ),
    (
        "errors.cpp",
        "int ok = 1;\nint bad = gone;\nstruct S { void f() { also_gone(); } int m = ok; };\n\
         int more = ok + nope;\n",
    ),
    (
        "macros.cpp",
        "#define ADD(a, b) ((a) + (b))\n#define LINE __LINE__\nint x = ADD(1, LINE);\n\
         namespace n { int y = ADD(x, 2); }\nusing namespace n;\nint z = y;\n",
    ),
];

/// FNV-1a, 64 bits.
fn fnv64(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

/// Every table of `fe` as text: each table as stored (its debug text, in
/// an order that does not vary between runs) and its dump, where it has
/// one.
fn all_text(fe: &FrontEnd<'_, '_>) -> String {
    let (ast, sm) = (fe.ast, fe.sm);
    let mut out = String::new();
    let mut part = |name: &str, s: String| {
        writeln!(out, "--- {name} {:016x} {}", fnv64(s.as_bytes()), s.len()).unwrap();
    };
    // The table's own maps iterate in a per-process order: its rows and
    // keys in id order, and its whole debug text as a sorted multiset of
    // lines.
    let rows: Vec<_> = ast.written_refs.iter().collect();
    part("refs.rows", format!("{rows:?}"));
    let keys: Vec<_> = ast.written_refs.subst_keys().collect();
    part("refs.keys", format!("{keys:?}"));
    let specs: Vec<_> = ast.written_refs.specs().collect();
    part("refs.specs", format!("{specs:?}"));
    let all = format!("{:#?}", ast.written_refs);
    // The cut's floors (round 3) are 0 on every unit here: the digests
    // stay those of the round-1 base.
    let mut lines: Vec<&str> =
        all.lines().filter(|l| !l.trim_start().starts_with("cut: CutFloors(")).collect();
    lines.sort_unstable();
    part("refs.lines", lines.join("\n"));
    part("refs.dump", ast.written_refs.dump(ast, sm, fe.main_file));
    part("extents", format!("{:?}", ast.decl_extents));
    part("extents.dump", ast.decl_extents.dump(ast, sm, fe.main_file));
    part("clauses", format!("{:?}", ast.clause_extents));
    part("fn_names", format!("{:?}", ast.fn_names));
    part("fn_names.dump", ast.fn_names.dump(ast, sm, fe.main_file));
    part("odr", format!("{:?}", ast.odr_uses));
    part("odr.dump", kiln_ast::odr_uses::dump(ast, sm, fe.main_file));
    part("builtins", format!("{:?}", ast.builtin_literals));
    let mut splits: Vec<_> = ast.split_greaters.iter().collect();
    splits.sort();
    part("splits", format!("{splits:?}"));
    let mut rparens: Vec<_> = ast.non_gluing_rparens.iter().collect();
    rparens.sort();
    part("rparens", format!("{rparens:?}"));
    part("ambient", format!("{:?}", fe.ambient_log));
    part("pos_reads", format!("{:?}", fe.pos_reads));
    part("answers", format!("{:?}", fe.answers));
    part("ordered", format!("{:?}", fe.ordered_pragmas));
    part("tokens", format!("{:?}", fe.token_table.map(kiln_parse::token_table::TokenTable::len)));
    out
}

/// (v) A unit processed to its end has every table byte for byte as
/// before the cut existed: the digests of `front_end_cut_rows.digests`
/// were taken with the build before the tables were cut (WP-5444's first
/// round), and match it. `KILN_CUT_ROWS_BLESS=1`
/// rewrites the file.
#[test]
fn complete_units_keep_every_table_byte_for_byte() {
    let s = Scratch::new("cut-rows-complete");
    let mut got = String::new();
    for (name, text) in COMPLETE {
        let main = s.write(name, text);
        let words = ["-std=c++26".to_owned(), "-fsyntax-only".to_owned(), main.clone()];
        let r = run_front_end("kiln++", &words, options(None), all_text).unwrap();
        assert!(r.unit_end.is_complete(), "{name}: {:?}", r.unit_end);
        writeln!(got, "{name} errors={}", r.errors).unwrap();
        got.push_str(&r.value.unwrap());
    }
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/front_end_cut_rows.digests");
    if std::env::var_os("KILN_CUT_ROWS_BLESS").is_some() {
        std::fs::write(&expected, &got).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&expected).unwrap_or_default(), got);
}

/// A class whose late part (`LATE`) names `NAME`, which the class's
/// completion checks (an access check, a name lookup); `gone_t` stops the
/// unit before the class completes.
const LATE_CHECK: &str = "\
struct P { private: int v; };
struct D {
  LATE
  gone_t m;
};
";

/// The late parts of [`LATE_CHECK`]: a member function body, a default
/// member initializer, a default argument (each reading the private `v`)
/// and a member function body naming an undeclared name; the name, and
/// the error its check gives when the class completes.
const LATE_CHECKS: [(&str, &str, DiagId); 4] = [
    ("int g(P& p) { return p.v; }", "v", DiagId::sema_access_member),
    ("int n = P().v;", "v", DiagId::sema_access_member),
    ("int h(int a = P().v);", "v", DiagId::sema_access_member),
    ("int k() { return undeclared_u; }", "undeclared_u", DiagId::sema_undeclared_var_use),
];

/// The span of `name` within `late` in `text`.
fn name_in(text: &str, late: &str, name: &str) -> Range<u32> {
    let at = offset(text, late) + offset(late, name);
    at..at + u32::try_from(name.len()).unwrap()
}

/// WP-5444's first review, finding 1: a late part of a class open at the
/// fatal error, sited before the fatal error, is parsed after it with
/// its diagnostics dropped. Its row would read as checked and clean; it
/// is in no table. The twin (`gone_t` declared) completes the class: the
/// row is there, with its error (for the member body, the access error at
/// offset 66).
#[test]
fn late_part_before_the_fatal_error_has_no_row() {
    let s = Scratch::new("cut-rows-late-check");
    for (late, name, error) in LATE_CHECKS {
        let text = LATE_CHECK.replace("LATE", late);
        let at = name_in(&text, late, name);
        // The twin: the class completes and its check reports the error.
        let twin = s.write("twin.cpp", &text.replace("gone_t", "int"));
        let r = run_cl(&[&twin], Some(0));
        assert!(r.unit_end.is_complete(), "{late}: {:?}", r.unit_end);
        let first = r.first_error.as_ref().unwrap();
        assert_eq!(first.id, Some(error), "{late}");
        let Physical::Known { loc, .. } = &first.physical else { panic!("{first:?}") };
        assert_eq!((loc.path.as_str(), loc.offset), (twin.as_str(), at.start), "{late}");
        if late.starts_with("int g") {
            assert_eq!(at.start, 66);
        }
        assert!(!r.value.unwrap().within(&twin, at.clone()).is_empty(), "{late}: the twin's row");
        // `-Wfatal-errors`: `gone_t` is the fatal error.
        let main = s.write("main.cpp", &text);
        let r = run_cl(&["-Wfatal-errors", &main], Some(0));
        let c = r.unit_end.cut_short().unwrap();
        assert_eq!(c.cause, CutCause::Fatal(DiagId::sema_unknown_typename), "{late}");
        let within = r.value.as_ref().unwrap().within(&main, at.clone());
        assert!(within.is_empty(), "{late}: {within:#?}");
        // The default limit: 19 errors before the class, `gone_t` the 20th.
        let mut limited = String::new();
        for i in 1..=19 {
            writeln!(limited, "int e{i} = gone{i};").unwrap();
        }
        let prefix = u32::try_from(limited.len()).unwrap();
        limited.push_str(&text);
        let main = s.write("limited.cpp", &limited);
        let r = run_cl(&[&main], None);
        let c = r.unit_end.cut_short().unwrap();
        assert_eq!(c.cause, CutCause::ErrorLimit { error: DiagId::sema_unknown_typename });
        let at = at.start + prefix..at.end + prefix;
        let within = r.value.as_ref().unwrap().within(&main, at);
        assert!(within.is_empty(), "{late}: {within:#?}");
    }
}

/// WP-5444's first review, finding 2: the cut is in `h.h`, and the
/// includer's rows are in another file, which no position orders against
/// it. The rule needs no order: the row of `a` in `int b = a;` (offset
/// 19) was recorded before the fatal error and is there; `int c = a;`,
/// never read, has none.
#[test]
fn rows_are_kept_by_recording_time_not_by_position() {
    let s = Scratch::new("cut-rows-no-order");
    let h = s.write("h.h", "#include \"nope.h\"\n");
    let text = "int a = 0;\nint b = a;\n#include \"h.h\"\nint c = a;\n";
    let main = s.write("main.cpp", text);
    let r = run(&main, None);
    let cut = r.unit_end.cut_short().unwrap();
    assert_eq!(cut.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    let CutPoint::At(at) = &cut.at else { panic!("{cut:?}") };
    assert_eq!(at.path, h);
    let t = r.value.as_ref().unwrap();
    assert!(t.has("refs", &main, 19..20), "{t:#?}");
    assert!(t.has_ref(&main, "a"));
    assert!(t.within(&main, offset(text, "int c")..u32::MAX).is_empty(), "{t:#?}");
    assert!(t.within(&h, 0..u32::MAX).is_empty(), "{t:#?}");
}

/// WP-5444's first review, finding 3: a cut in the parse cuts
/// instantiation, even with nothing queued at the fatal error: `f<int>`
/// would have been instantiated by the text after it. The twin, without
/// the `#include`, records the specialization.
#[test]
fn every_cut_in_the_parse_cuts_instantiation() {
    let s = Scratch::new("cut-rows-instantiation");
    let text = "int g(int);\ntemplate <class T> int f(T t) { return g(t); }\nint a = 0;\n\
                #include \"nope.h\"\nint x = f(1);\n";
    let specs = |fe: &FrontEnd<'_, '_>| fe.ast.written_refs.specs().count();
    let words = |main: &str| ["-std=c++26", "-fsyntax-only", main].map(str::to_owned);
    let main = s.write("cut.cpp", text);
    let r = run_front_end("kiln++", &words(&main), options(None), specs).unwrap();
    let c = r.unit_end.cut_short().unwrap();
    assert_eq!(c.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    assert!(c.instantiation_cut, "{c:?}");
    let twin = s.write("twin.cpp", &text.replace("#include \"nope.h\"\n", ""));
    let r = run_front_end("kiln++", &words(&twin), options(None), specs).unwrap();
    assert!(r.unit_end.is_complete(), "{:?}", r.unit_end);
    assert_eq!(r.value, Some(1));
}

/// A fatal error raised by Sema inside a member body parsed when its
/// class completes: the rest of the body comes from saved tokens, with no
/// preprocessor pull before the class ends, so only the mark at the
/// emission itself keeps its rows out. The twin declares `gone_f`.
#[test]
fn fatal_error_in_a_replayed_body_drops_the_rest_of_it() {
    let s = Scratch::new("cut-rows-replayed-fatal");
    let text = "int g_v = 0;\nDECL\nstruct S {\n  void f() { gone_f(); int k = g_v; }\n};\n\
                int after = g_v;\n";
    let late = "int k = g_v;";
    let twin = text.replace("DECL", "void gone_f();");
    let twin_main = s.write("twin.cpp", &twin);
    let r = run_cl(&["-Wfatal-errors", &twin_main], Some(0));
    assert!(r.unit_end.is_complete(), "{:?}", r.unit_end);
    assert!(r.value.unwrap().has("refs", &twin_main, span(&twin, late)));
    let text = text.replace("DECL", "");
    let main = s.write("main.cpp", &text);
    let r = run_cl(&["-Wfatal-errors", &main], Some(0));
    let cut = r.unit_end.cut_short().unwrap();
    assert!(matches!(cut.cause, CutCause::Fatal(_)), "{cut:?}");
    let t = r.value.as_ref().unwrap();
    assert!(t.within(&main, span(&text, late)).is_empty(), "{t:#?}");
    assert!(t.within(&main, offset(&text, "int after")..u32::MAX).is_empty(), "{t:#?}");
    assert!(t.has_extent("g_v"), "the row before: {t:#?}");
}

/// The command line never cuts (`ParseOptions::cut_at_fatal` is the
/// library entry's): its dumps of a cut-short unit, with the late rows of
/// the class left open, are byte for byte those of the build before the
/// tables were cut. `front_end_cut_rows.cli` was taken with that build
/// (WP-5444's first round); `KILN_CUT_ROWS_BLESS=1` rewrites it.
#[test]
fn command_line_dumps_of_a_cut_unit_are_unchanged() {
    let s = Scratch::new("cut-rows-cli");
    let mut got = String::new();
    let cuts = [
        ("limit.cpp", "  gone_t1 bad1;\n  gone_t2 bad2;\n", "-ferror-limit=1"),
        ("fatal.cpp", "#include \"nope.h\"\n", "-ferror-limit=0"),
    ];
    for (name, cut, limit) in cuts {
        let main = s.write(name, &OPEN_CLASS.replace("CUT", cut));
        let dir = Path::new(&main).parent().unwrap().to_str().unwrap().to_owned();
        let (out, err) = (SharedBuffer::new(), SharedBuffer::new());
        let io = Io {
            stdout: Box::new(out.clone()),
            stderr: SharedWriter::new(err.clone()),
            stdin: Box::new(std::io::empty()),
        };
        let words = [
            "-std=c++26",
            "-fsyntax-only",
            limit,
            "-fkiln-dump-written-refs",
            "-fkiln-dump-decl-extents",
            &main,
        ]
        .map(str::to_owned);
        let rc = run_as("kiln++", &words, io);
        let text = format!(
            "=== {name} rc={rc}\n--- stdout\n{}--- stderr\n{}",
            out.contents(),
            err.contents()
        );
        got.push_str(&text.replace(&dir, "DIR"));
    }
    // The late rows are in the dumps: the read of `odr_body_v` in the
    // replayed member body, in both units.
    let late = "'odr_body_v' -> odr_body_v@2:5 in=Late::local_in_body";
    assert_eq!(got.matches(late).count(), 2, "{got}");
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/front_end_cut_rows.cli");
    if std::env::var_os("KILN_CUT_ROWS_BLESS").is_some() {
        std::fs::write(&expected, &got).unwrap();
    }
    assert_eq!(std::fs::read_to_string(&expected).unwrap_or_default(), got);
}

/// One written-reference row of the main file: its offset, its text, and
/// the entity it names: the offset of the entity's declaration, or of the
/// pattern it was instantiated from, and whether it is a specialization.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RefRow {
    offset: u32,
    text: String,
    entity: Option<(u32, bool)>,
}

/// The written-reference rows of the main file, and the number of live
/// per-specialization rows.
fn ref_rows(fe: &FrontEnd<'_, '_>) -> (Vec<RefRow>, usize) {
    let (ast, sm) = (fe.ast, fe.sm);
    let main = fe.main_file.map(|f| sm.file_name(f).to_owned()).unwrap_or_default();
    let decl_at = |d: DeclId| place(sm, ast.decls.get(d).loc()).map_or(u32::MAX, |(_, o)| o);
    let mut rows = Vec::new();
    for (_, r) in ast.written_refs.iter() {
        let Some((file, offset)) = place(sm, r.range.lo) else { continue };
        if file != main {
            continue;
        }
        let entity = r.entity.map(|e| match ast.instantiated_from(e) {
            Some(p) => (decl_at(p), true),
            None => (decl_at(e), false),
        });
        rows.push(RefRow {
            offset,
            text: sm.span_text(r.range).unwrap_or_default().to_owned(),
            entity,
        });
    }
    (rows, ast.written_refs.specs().count())
}

/// Runs `cl` with every table on, reading [`ref_rows`].
fn run_rows(cl: &[&str], limit: Option<u32>) -> FrontEndReport<(Vec<RefRow>, usize)> {
    let mut words = vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()];
    words.extend(cl.iter().map(|&w| w.to_owned()));
    run_front_end("kiln++", &words, options(limit), ref_rows).unwrap()
}
