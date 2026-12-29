//! The per-site tables of the library entry and of the command line
//! (spec/driver.md "Front-end library entry", WP-5444): a unit processed
//! to its end keeps every table byte for byte, and the command line's
//! dumps of a unit cut short are unchanged. The entry hands out nothing
//! per site of a unit cut short (`front_end_withheld`).
#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::Path;

use kiln_diag::SharedBuffer;
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{Io, SharedWriter, run_as};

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

/// A class left open at the fatal error: its member bodies, default
/// argument, default member initializer, noexcept-specification and
/// ctor-initializer come before it in the text, but they are parsed when
/// the class is complete, after it. `CUT` is replaced by what stops the
/// unit.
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
    let mut lines: Vec<&str> = all.lines().collect();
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

/// A unit processed to its end has every table byte for byte as before
/// WP-5444: the digests of `front_end_cut_rows.digests` were taken with
/// the build of its first round, before any table was cut, and match it.
/// Re-taken since for fifteen earlier packages and WP-6865, each time for
/// new written-reference fields and in `refs.lines` only:
/// WP-5457's `ns_layout_choice` line, WP-5450's
/// `formed` table (without its lines `refs.lines` has the earlier digest on
/// the three units where that table is empty), WP-5479's
/// `delegation_roles`, `produced_place_links`, and `fn_sig_keys` fields on
/// `SubstTable` (+89 bytes in `refs.lines` on all four units), WP-5764's
/// empty `def_only` table (+18 bytes, on all four units), WP-5579's
/// `pseudo_dtors` table, empty in all four units (+22 bytes in each),
/// WP-5745's `entity_dump`, `key_skips`, `skipped_names` and `key_exempt`
/// fields on `SubstTable`, all empty (+102 bytes on all four), WP-5613's
/// `attempts` field on `SubstTable`, whose maps are empty on all four
/// (+214 bytes in `refs.lines` on each), WP-5763's
/// `candidates` table and `AdlSet::found` with the found sets that only they
/// name (+82, +1180, +960, and +82 bytes in `refs.lines`; 82 is the empty
/// table), WP-6214's `judged_checks` map on `SubstTable`, empty on all
/// four (+27 bytes in `refs.lines` on each), WP-5689's `elaborated_tags`
/// list, empty on all four (+25 bytes in `refs.lines` on each), WP-6249's
/// empty `skip_stops` table (+24 bytes on all four), WP-5560's
/// `reflect_operands` field, empty here (+26 bytes on all four units),
/// WP-6333's four maps in `attempts`, all empty (+99 bytes on all four),
/// WP-5770's empty `object_lookups` table (+105 bytes on all four units),
/// WP-6602's `unattached_from` field on `WrittenRefs`, `None` on all
/// four (+27 bytes in `refs.lines` on each), and WP-6865's
/// `AdlSet::unsearched`, empty on every set (+28 bytes in `refs.lines` for
/// each of the two sets of `templates.cpp` and of `errors.cpp`; the other
/// two units have none). Re-taken for WP-6897 in the `builtins` lines only:
/// the literal table's `tokens` map with each token's class (+75, +12, +12
/// and +76 bytes; 12 is the empty map).
/// `KILN_CUT_ROWS_BLESS=1` rewrites the file. The target is pinned: the
/// tables' debug text holds
/// declaration ids, which follow the target's predeclared entities, so the
/// digests of one target are not another's.
#[test]
fn complete_units_keep_every_table_byte_for_byte() {
    let s = Scratch::new("cut-rows-complete");
    let mut got = String::new();
    for (name, text) in COMPLETE {
        let main = s.write(name, text);
        let words = [
            "--target=aarch64-unknown-linux-gnu".to_owned(),
            "-std=c++26".to_owned(),
            "-fsyntax-only".to_owned(),
            main.clone(),
        ];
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

/// The command line is not gated: its dumps of a unit cut short, with the
/// late rows of the class left open, are byte for byte those of the build
/// of WP-5444's first round. `front_end_cut_rows.cli` was taken with that build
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
