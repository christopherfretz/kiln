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
    kept_rows_match_twin(&[("main.cpp", &text)], &[], Some(1));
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
    kept_rows_match_twin(&[("main.cpp", &text)], &[], None);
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
    kept_rows_match_twin(&[("main.cpp", text)], &[], Some(1));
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
        kept_rows_match_twin(&[("main.cpp", text), ("h.h", &h_text)], &[], limit);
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
    kept_rows_match_twin(&[("main.cpp", text), ("h.h", "  g_v++;\n")], &[], Some(1));
}

/// (iii) Read ahead before the fatal error, parsed after it: the
/// statement `T(x)` is a declaration or an expression; deciding reads the
/// tokens after `)`, and reading on raises the fatal error. The rows of
/// that statement are recorded after it, so they go, though their sites
/// come before the cut.
#[test]
fn rows_of_tokens_read_ahead_of_the_cut_are_dropped() {
    let s = Scratch::new("cut-rows-lookahead");
    // With `T` a class its call is resolved after the `)`. With `T` a
    // typedef of `int` and `+ 1` after the directive, the second
    // statement's rows are complete when read, and equal to the twin's:
    // only the mark at the read ahead drops them.
    let class = "struct T { T(int); };\nint x_v = 1;\nvoid f() {\n  T(x_v);\n  T(x_v)\n\
                 #include \"nope.h\"\n  ;\n}\n";
    read_ahead_of_the_cut(&s, class, "  T(x_v);");
    let typedef = "typedef int T;\nint x_v = 1;\nvoid f() {\n  T(x_v) + 1;\n  T(x_v)\n\
                   #include \"nope.h\"\n  + 1;\n}\n";
    read_ahead_of_the_cut(&s, typedef, "  T(x_v) + 1;");
}

fn read_ahead_of_the_cut(s: &Scratch, text: &str, first: &str) {
    let main = s.write("main.cpp", text);
    let r = run(&main, None);
    let c = r.unit_end.cut_short().unwrap();
    assert_eq!(c.cause, CutCause::Fatal(DiagId::pp_file_not_found));
    let t = r.value.unwrap();
    assert!(t.has("refs", &main, span(text, first)), "the first statement: {t:#?}");
    let second = offset(text, "  T(x_v)\n");
    assert!(t.within(&main, second..u32::MAX).is_empty(), "{t:#?}");
    kept_rows_match_twin(&[("main.cpp", text)], &[], None);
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
    kept_rows_match_twin(&[("main.cpp", text)], &[], None);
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
        kept_rows_match_twin(&[("main.cpp", &text)], &["-Wfatal-errors"], Some(0));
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
        kept_rows_match_twin(&[("limited.cpp", &limited)], &[], None);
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
    kept_rows_match_twin(&[("main.cpp", text), ("h.h", "#include \"nope.h\"\n")], &[], None);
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
    kept_rows_match_twin(&[("main.cpp", text)], &[], None);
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
    kept_rows_match_twin(&[("main.cpp", &text)], &["-Wfatal-errors"], Some(0));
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

/// The written-reference rows of the main file.
fn ref_rows(fe: &FrontEnd<'_, '_>) -> Vec<RefRow> {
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
        let text = sm.span_text(r.range).unwrap_or_default().to_owned();
        rows.push(RefRow { offset, text, entity });
    }
    rows
}

/// Runs `cl` (after `-std=c++26 -fsyntax-only`) with every table on,
/// reading [`ref_rows`].
fn run_rows(cl: &[&str], limit: Option<u32>) -> FrontEndReport<Vec<RefRow>> {
    let mut words = vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()];
    words.extend(cl.iter().map(|&w| w.to_owned()));
    run_front_end("kiln++", &words, options(limit), ref_rows).unwrap()
}

/// The row of `rows` at `offset` spelling `text`.
fn row_at<'a>(rows: &'a [RefRow], offset: u32, text: &str) -> Option<&'a RefRow> {
    rows.iter().find(|r| r.offset == offset && r.text == text)
}

/// Every row of the written-reference table, field by field: each entry
/// with its side data, by id; the live per-specialization rows and the
/// keys, by id.
#[derive(Debug, Default)]
struct AllRows {
    refs: Vec<String>,
    specs: Vec<(usize, String)>,
    keys: Vec<String>,
    owners: Vec<(DeclId, DeclId)>,
}

fn all_rows(fe: &FrontEnd<'_, '_>) -> AllRows {
    let w = &fe.ast.written_refs;
    let refs = w
        .iter()
        .map(|(id, r)| {
            format!(
                "{id:?} {r:?} declared={:?} companion={} failed={} lead={:?} udir={:?} \
                 path={:?} routes={:?} flags={} found={:?} adl={:?} mark={:?} search={:?} \
                 tid={:?} holders={:?}",
                w.declared(id),
                w.is_dtor_companion(id),
                w.is_failed_unqual_member_call(id),
                w.lead(id),
                w.using_directive(id),
                w.ref_udir_path_status(id),
                w.routes(id),
                w.route_flags(id),
                w.found_at_definition(id),
                w.adl_set(id),
                w.mark_of(id),
                w.search(id),
                w.template_id_recognition(id),
                w.holders(id),
            )
        })
        .collect();
    let specs = w.specs().map(|(id, r)| (id.index(), format!("{r:?}"))).collect();
    let keys = w.subst_keys().map(|(id, k)| format!("{id:?} {k:?}")).collect();
    let mut owners = w.prototype_param_owners().to_vec();
    owners.extend_from_slice(w.member_default_spec_owners());
    AllRows { refs, specs, keys, owners }
}

/// The property of the cut (spec/parse.md §2.9): every row a cut unit
/// keeps equals, field by field, the row of the same id in its twin, the
/// same text that does not stop (the missing headers exist, no
/// `-Wfatal-errors`, no error limit). `files` are written into a
/// directory of their own for each unit, the first is the main file;
/// `cl` holds the flags. Returns the rows the cut unit keeps and the
/// twin's, of each kind.
fn kept_rows_match_twin(files: &[(&str, &str)], cl: &[&str], limit: Option<u32>) -> Kept {
    let unit = |twin: bool| {
        let s = Scratch::new(if twin { "cut-rows-twin" } else { "cut-rows-cut" });
        let paths: Vec<String> = files.iter().map(|&(n, t)| s.write(n, t)).collect();
        let mut words = vec!["-std=c++26".to_owned(), "-fsyntax-only".to_owned()];
        let mut limit = limit;
        if twin {
            if !files.iter().any(|&(n, _)| n == "nope.h") {
                s.write("nope.h", "");
            }
            limit = Some(0);
        }
        words.extend(cl.iter().filter(|&&w| !twin || w != "-Wfatal-errors").map(|&w| w.to_owned()));
        words.push(paths[0].clone());
        run_front_end("kiln++", &words, options(limit), all_rows).unwrap()
    };
    let (cut, twin) = (unit(false), unit(true));
    assert!(cut.unit_end.cut_short().is_some(), "{:?}", cut.unit_end);
    assert!(twin.unit_end.is_complete(), "the twin: {:?}", twin.unit_end);
    let (cut, twin) = (cut.value.unwrap(), twin.value.unwrap());
    assert!(cut.refs.len() <= twin.refs.len());
    for (kept, theirs) in cut.refs.iter().zip(&twin.refs) {
        assert_eq!(kept, theirs, "a kept row differs from its twin's");
    }
    for (id, kept) in &cut.specs {
        let theirs = twin.specs.iter().find(|(t, _)| t == id).map(|(_, r)| r);
        assert_eq!(Some(kept), theirs, "a kept per-specialization row differs from its twin's");
    }
    for (kept, theirs) in cut.keys.iter().zip(&twin.keys) {
        assert_eq!(kept, theirs, "a kept key differs from its twin's");
    }
    assert!(cut.keys.len() <= twin.keys.len());
    for link in &cut.owners {
        assert!(twin.owners.contains(link), "a kept owner link {link:?} is not the twin's");
    }
    Kept {
        rows: (cut.refs.len(), twin.refs.len()),
        specs: (cut.specs.len(), twin.specs.len()),
        keys: (cut.keys.len(), twin.keys.len()),
        owners: (cut.owners.len(), twin.owners.len()),
    }
}

/// What [`kept_rows_match_twin`] counted: (the cut unit's, the twin's).
#[derive(Debug, PartialEq, Eq)]
struct Kept {
    rows: (usize, usize),
    specs: (usize, usize),
    keys: (usize, usize),
    owners: (usize, usize),
}

/// The overloaded `f` of WP-5444's second review, finding 4.
const F4: &str = "template <class T> void f(T) {}\nvoid f(long) {}\n\
                  [[deprecated]] int dep = 0;\nvoid g() { f(dep); }\n";

/// WP-5444's second review, finding 4: the callee `f` awaits overload
/// resolution when the fatal error is raised at `dep`; the call is
/// resolved after it, with the semantics after a fatal error (`f(long)`).
/// The row was not complete at the fatal error: it is not kept. The twin
/// (no fatal error) names `f<int>`. Both routes: `-Wfatal-errors`, and an
/// error limit of 1 reached at `dep`.
#[test]
fn callee_resolved_after_the_fatal_error_is_dropped() {
    let s = Scratch::new("cut-rows-f4");
    for (prefix, cl, limit) in [
        ("", &["-Werror=deprecated-declarations", "-Wfatal-errors"][..], Some(0)),
        ("int e0 = gone0;\n", &["-Werror=deprecated-declarations"][..], Some(1)),
    ] {
        let text = format!("{prefix}{F4}");
        let main = s.write("f4.cpp", &text);
        let (at_f, at_dep) = (offset(&text, "f(dep)"), offset(&text, "dep)"));
        let mut words = cl.to_vec();
        words.push(&main);
        let r = run_rows(&words, limit);
        let c = r.unit_end.cut_short().unwrap();
        let expected = if prefix.is_empty() {
            CutCause::Fatal(DiagId::sema_deprecated)
        } else {
            CutCause::ErrorLimit { error: DiagId::sema_deprecated }
        };
        assert_eq!(c.cause, expected);
        let CutPoint::At(at) = &c.at else { panic!("{c:?}") };
        assert_eq!(at.offset, at_dep);
        let rows = r.value.unwrap();
        assert_eq!(row_at(&rows, at_f, "f"), None, "{rows:#?}");
        assert!(rows.iter().all(|r| r.offset < at_f), "{rows:#?}");
        // The twin names the specialization of the template.
        let twin = run_rows(&[cl[0], &main], Some(0));
        assert!(twin.unit_end.is_complete(), "{:?}", twin.unit_end);
        let rows = twin.value.unwrap();
        let pattern = offset(&text, "f(T)");
        assert_eq!(row_at(&rows, at_f, "f").unwrap().entity, Some((pattern, true)), "{rows:#?}");
        kept_rows_match_twin(&[("f4.cpp", &text)], cl, limit);
    }
}

/// A callee awaiting overload resolution at the fatal error and never
/// resolved after it (the error limit is reached in its argument): not
/// complete at the fatal error, not kept.
#[test]
fn callee_awaiting_resolution_at_the_fatal_error_is_dropped() {
    let s = Scratch::new("cut-rows-awaiting");
    let mut text = String::new();
    for i in 1..=19 {
        writeln!(text, "int e{i} = gone{i};").unwrap();
    }
    text.push_str("template <class T> void f(T) {}\nvoid f(long) {}\nvoid g() { f(gone20); }\n");
    let main = s.write("main.cpp", &text);
    let r = run_rows(&[&main], None);
    let c = r.unit_end.cut_short().unwrap();
    assert_eq!(c.cause, CutCause::ErrorLimit { error: DiagId::sema_undeclared_var_use });
    let rows = r.value.unwrap();
    assert_eq!(row_at(&rows, offset(&text, "f(gone20)"), "f"), None, "{rows:#?}");
    assert!(row_at(&rows, offset(&text, "gone19"), "gone19").is_some(), "{rows:#?}");
    kept_rows_match_twin(&[("main.cpp", &text)], &[], None);
}

/// A template callee recorded as dependent before its arguments, and
/// resolved at the definition once they are not: at the fatal error
/// raised in its arguments its call is open, so the row is not kept
/// (both routes, and a fatal `#include` between the arguments). A
/// dependent call closed before the fatal error in the same unit is
/// complete: kept, and equal to the twin's.
#[test]
fn dependent_callee_of_a_call_open_at_the_fatal_error_is_dropped() {
    let s = Scratch::new("cut-rows-open-call");
    let head = "template <class T> void f(T) {}\nvoid f(long) {}\n\
                [[deprecated]] int dep = 0;\ntemplate <class T> void h(T t) { f(t); }\n";
    let cases = [
        ("", "f(dep)", &["-Werror=deprecated-declarations", "-Wfatal-errors"][..], Some(0)),
        ("int e0 = gone0;\n", "f(dep)", &["-Werror=deprecated-declarations"][..], Some(1)),
        ("", "f(\n#include \"nope.h\"\n1)", &[][..], None),
    ];
    for (prefix, call, cl, limit) in cases {
        let text = format!("{prefix}{head}template <class T> void g(T) {{ {call}; }}\nint z;\n");
        let main = s.write("main.cpp", &text);
        let mut words = cl.to_vec();
        words.push(&main);
        let r = run_rows(&words, limit);
        assert!(r.unit_end.cut_short().is_some(), "{call}: {:?}", r.unit_end);
        let rows = r.value.unwrap();
        let (at_h, at_g) = (offset(&text, "f(t)"), offset(&text, call));
        assert_eq!(row_at(&rows, at_g, "f"), None, "{call}: {rows:#?}");
        // The dependent call closed before the fatal error.
        let closed = row_at(&rows, at_h, "f").unwrap_or_else(|| panic!("{call}: {rows:#?}"));
        assert_eq!(closed.entity, None, "{call}");
        // The twin resolves the open call's callee at the definition.
        let twin = s.write("twin.cpp", &text.replace("#include \"nope.h\"", "                 "));
        let mut words: Vec<&str> = cl.iter().copied().filter(|&w| w != "-Wfatal-errors").collect();
        words.push(&twin);
        let r = run_rows(&words, Some(0));
        assert!(r.unit_end.is_complete(), "{call}: {:?}", r.unit_end);
        let rows = r.value.unwrap();
        let pattern = offset(&text, "f(T)");
        let resolved = row_at(&rows, at_g, "f").unwrap_or_else(|| panic!("{call}: {rows:#?}"));
        assert_eq!(resolved.entity, Some((pattern, true)), "{call}");
        assert_eq!(row_at(&rows, at_h, "f"), Some(closed), "{call}");
        kept_rows_match_twin(&[("main.cpp", &text)], cl, limit);
    }
}

/// A row written in place after the fatal error by the end of the
/// declaration open at it: the mem-initializer-id `m` gets its member when
/// its initializer is done (`set_target`), and the declaration claims its
/// rows at its end. No row of the constructor's definition is kept; the
/// twin names `S::m`.
#[test]
fn rows_of_a_declaration_open_at_the_fatal_error_are_dropped() {
    let s = Scratch::new("cut-rows-mem-init");
    let text = "struct S { int m; S(); };\n[[deprecated]] int dep = 0;\nS::S() : m(dep) {}\n";
    let cl = ["-Werror=deprecated-declarations", "-Wfatal-errors"];
    let main = s.write("main.cpp", text);
    let r = run_rows(&[cl[0], cl[1], &main], Some(0));
    let c = r.unit_end.cut_short().unwrap();
    assert_eq!(c.cause, CutCause::Fatal(DiagId::sema_deprecated));
    let rows = r.value.unwrap();
    let def = offset(text, "S::S()");
    assert!(rows.iter().all(|r| r.offset < def), "{rows:#?}");
    let r = run_rows(&[cl[0], &main], Some(0));
    assert!(r.unit_end.is_complete(), "{:?}", r.unit_end);
    let rows = r.value.unwrap();
    let m = row_at(&rows, offset(text, "m(dep)"), "m").unwrap();
    assert_eq!(m.entity, Some((offset(text, "m; S()"), false)));
    kept_rows_match_twin(&[("main.cpp", text)], &cl, Some(0));
}

/// The mem-initializer-id of a constructor defined in its class: its row
/// is recorded when the replayed ctor-initializer is read, before the
/// fatal error at `dep`, and gets its member (`set_target`) when the
/// initializer is done, after it. No declaration claims it later: only
/// the choke point drops it. The twin names `S::m`.
#[test]
fn mem_initializer_completed_after_the_fatal_error_is_dropped() {
    let s = Scratch::new("cut-rows-inline-mem-init");
    let text = "[[deprecated]] int dep = 0;\nstruct S { int m; S() : m(dep) {} };\n";
    let cl = ["-Werror=deprecated-declarations", "-Wfatal-errors"];
    let main = s.write("main.cpp", text);
    let r = run_rows(&[cl[0], cl[1], &main], Some(0));
    let c = r.unit_end.cut_short().unwrap();
    assert_eq!(c.cause, CutCause::Fatal(DiagId::sema_deprecated));
    let rows = r.value.unwrap();
    let at = offset(text, "m(dep)");
    assert_eq!(row_at(&rows, at, "m"), None, "{rows:#?}");
    let r = run_rows(&[cl[0], &main], Some(0));
    let rows = r.value.unwrap();
    assert_eq!(row_at(&rows, at, "m").unwrap().entity, Some((offset(text, "m; S()"), false)));
    kept_rows_match_twin(&[("main.cpp", text)], &cl, Some(0));
}

/// Owner links of prototype parameters recorded after the fatal error are
/// not kept; the twin has them. A member function body replayed after the
/// fatal error (its class was open at it) declares a function pointer
/// (parameter and owner made after the fatal error). An alias declaration
/// open at the fatal error claims its parameters at its end, `p` made
/// before the fatal error, `q` after it.
#[test]
fn owner_links_recorded_after_the_fatal_error_are_dropped() {
    let body =
        "struct C {\n  void m() { void (*cb)(int p) = nullptr; (void)cb; }\n  gone_t k;\n};\n";
    let k = kept_rows_match_twin(&[("main.cpp", body)], &["-Wfatal-errors"], Some(0));
    assert_eq!(k.owners, (0, 1));
    let alias = "[[deprecated]] typedef int D;\nusing A = void (*)(int p, D q);\n";
    let cl = ["-Werror=deprecated-declarations", "-Wfatal-errors"];
    let k = kept_rows_match_twin(&[("main.cpp", alias)], &cl, Some(0));
    assert_eq!(k.owners, (0, 2));
}

/// A function template-id re-pointed at its target after the fatal error
/// (the constructor's overload resolution converts `f<int>` once the
/// arguments are done): it awaits that conversion at the fatal error, so
/// it is not complete then and is not kept. The twin names `f<int>`.
#[test]
fn template_id_re_pointed_after_the_fatal_error_is_dropped() {
    let s = Scratch::new("cut-rows-repoint");
    let text = "template <class T> void f(T) {}\nvoid f(long) {}\n[[deprecated]] int dep = 0;\n\
                struct P { P(void (*)(int), int); };\nP p(f<int>, dep);\n";
    let cl = ["-Werror=deprecated-declarations", "-Wfatal-errors"];
    let main = s.write("main.cpp", text);
    let at = offset(text, "f<int>, dep");
    let r = run_rows(&[cl[0], cl[1], &main], Some(0));
    assert!(r.unit_end.cut_short().is_some(), "{:?}", r.unit_end);
    let rows = r.value.unwrap();
    assert_eq!(row_at(&rows, at, "f"), None, "{rows:#?}");
    assert!(row_at(&rows, offset(text, "P p("), "P").is_some(), "{rows:#?}");
    let r = run_rows(&[cl[0], &main], Some(0));
    let rows = r.value.unwrap();
    assert_eq!(row_at(&rows, at, "f").unwrap().entity, Some((offset(text, "f(T)"), true)));
    kept_rows_match_twin(&[("main.cpp", text)], &cl, Some(0));
}

/// A fatal error raised in an instantiation at the end of the unit (the
/// instantiation goes on after it): the rows, per-specialization rows and
/// keys recorded before it are kept, equal to the twin's; those recorded
/// after it are not. `f<int>`'s first `helper(t)` has its per-specialization
/// row, the second has none; the partial specialization's keys are
/// committed when `P<int*>` and `P<long*>` are complete, after the fatal
/// error; an alias's per-specialization rows likewise.
#[test]
fn fatal_error_in_an_instantiation_keeps_the_rows_before_it() {
    let cases = [
        (
            "void helper(int);\ntemplate <class T> void f(T t) { helper(t); t.gone(); helper(t); }\n\
             int x = (f(1), 0);\n",
            (8, 8),
            (1, 3),
            (0, 0),
        ),
        (
            "template <class T> struct P {};\ntemplate <class T> struct P<T*> { int v; };\n\
             template <class T> void f(T t) { P<T*> a; t.gone(); P<long*> b; }\nint x = (f(1), 0);\n",
            (9, 9),
            (0, 1),
            (0, 2),
        ),
        (
            "template <class T> using A = T*;\nvoid helper(int);\ntemplate <class T> void f(T t) \
             { A<T> p = &t; helper(t); t.gone(); A<long> q = nullptr; helper(t); }\nint x = (f(1), 0);\n",
            (14, 14),
            (2, 4),
            (0, 0),
        ),
    ];
    for (text, rows, specs, keys) in cases {
        let k = kept_rows_match_twin(&[("main.cpp", text)], &["-Wfatal-errors"], Some(0));
        assert_eq!((k.rows, k.specs, k.keys), (rows, specs, keys), "{text}");
    }
}

/// A namespace open at the fatal error: its header is recorded before its
/// body and its row at its close, so neither is kept; the declarations
/// completed in it before the fatal error keep theirs.
#[test]
fn namespace_open_at_the_fatal_error_has_no_header() {
    let s = Scratch::new("cut-rows-namespace");
    // `x2`'s end action reads the token after it, raising the fatal
    // error: it is not complete then.
    let text = "int a;\nnamespace N {\nint x;\nint x2;\n#include \"nope.h\"\nint y;\n}\n";
    let main = s.write("main.cpp", text);
    let heads = |fe: &FrontEnd<'_, '_>| {
        let n = fe.ast.decls.ids().find(|&d| name_of(fe.ast, d) == "N").unwrap();
        (fe.ast.decl_extents.namespace_head(n).is_some(), fe.ast.decl_extent(n).is_some())
    };
    let words = |m: &str| ["-std=c++26", "-fsyntax-only", m].map(str::to_owned);
    let r = run_front_end("kiln++", &words(&main), options(None), heads).unwrap();
    assert!(r.unit_end.cut_short().is_some(), "{:?}", r.unit_end);
    assert_eq!(r.value, Some((false, false)));
    let t = run(&main, None).value.unwrap();
    assert!(t.has_extent("x") && !t.has_extent("x2") && !t.has_extent("y"), "{t:#?}");
    kept_rows_match_twin(&[("main.cpp", text)], &[], None);
    let twin = s.write("twin.cpp", &text.replace("#include \"nope.h\"", "                 "));
    let r = run_front_end("kiln++", &words(&twin), options(None), heads).unwrap();
    assert_eq!(r.value, Some((true, true)));
}

/// The measured unit of WP-5444's third round: standard headers, a
/// function, then an `#include` not found. Nothing is in flight at the
/// fatal error: every row recorded before it is kept (the template
/// callees of the headers, dependent and resolved per specialization,
/// are complete), and each equals the twin's.
#[test]
fn standard_headers_then_a_fatal_include_keep_every_row_before_it() {
    let body = "#include <vector>\n#include <string>\nint main() { std::vector<int> v; \
                v.push_back(1); std::string s = \"x\"; return v[0] + s.size(); }\n";
    let text = format!("{body}#include \"nope.h\"\n");
    let Kept { rows: (kept, twin), .. } = kept_rows_match_twin(&[("main.cpp", &text)], &[], None);
    // The unit without the directive records the same rows, as many.
    let s = Scratch::new("cut-rows-std-plain");
    let plain = s.write("main.cpp", &format!("{body}                 \n"));
    let words = ["-std=c++26", "-fsyntax-only", &plain].map(str::to_owned);
    let count = |fe: &FrontEnd<'_, '_>| fe.ast.written_refs.len();
    let r = run_front_end("kiln++", &words, options(None), count).unwrap();
    assert!(r.unit_end.is_complete(), "{:?}", r.unit_end);
    assert_eq!(Some(kept), r.value, "kept {kept} of the twin's {twin}");
    eprintln!("kept {kept} rows; the twin has {twin}");
}
