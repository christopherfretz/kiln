//! Written ranges of the preprocessing record (spec/pp.md "Written
//! ranges", WP-4966): the bytes a token span is written as and their place
//! (file text, an argument's text, a replacement list), or the reason
//! there are none ([cpp.replace], [cpp.subst], [cpp.stringize],
//! [cpp.concat], [cpp.rescan], [lex.phases]/1.2).

mod common;

use common::PREDEFINES;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std, TokKind};
use kiln_pp::{
    MemoryResolver, NoWritten, Place, PpOptions, PpRecord, PpRecordScope, Preprocessor, SpelledIn,
    Written,
};
use kiln_source::{Loc, SourceManager, Span};

/// One run's record and the tokens the parser got, `(span, spelling)`.
struct Run<'a> {
    sm: &'a SourceManager,
    interner: &'a Interner,
    rec: &'a PpRecord,
    toks: &'a [(Span, String)],
}

/// Runs `src` (main file `t.cpp`) with recording on, options adjusted by
/// `cfg`, and calls `f` with the run.
fn with_opts<R>(src: &str, cfg: impl FnOnce(&mut PpOptions), f: impl FnOnce(&Run<'_>) -> R) -> R {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.pp_record = true;
    cfg(&mut opts);
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(MemoryResolver::new()));
    pp.enter_main_file(main);
    let mut toks = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        toks.push((t.span, kiln_lex::spelling(&sm, &t, pp.lex_options()).into_owned()));
    }
    let rec = pp.record().expect("recording is on");
    f(&Run { sm: &sm, interner: &interner, rec, toks: &toks })
}

fn with_record<R>(src: &str, f: impl FnOnce(&Run<'_>) -> R) -> R {
    with_opts(src, |_| {}, f)
}

impl Run<'_> {
    /// The index of the `nth` token spelled `first`.
    fn find(&self, first: &str, nth: usize) -> usize {
        let mut seen = self.toks.iter().enumerate().filter(|(_, t)| t.1 == first);
        seen.nth(nth).unwrap_or_else(|| panic!("no token {first} #{nth}")).0
    }

    /// The span of `count` tokens from the `nth` token spelled `first`.
    fn span(&self, first: &str, nth: usize, count: usize) -> (usize, Span) {
        let i = self.find(first, nth);
        (i, Span::new(self.toks[i].0.lo, self.toks[i + count - 1].0.hi))
    }

    /// The written range of `count` tokens from the `nth` token spelled
    /// `first`, printed with its place; for `Ok`, every token of the span
    /// is checked against `spelled_in` (W4).
    fn written(&self, first: &str, nth: usize, count: usize) -> String {
        let (i, span) = self.span(first, nth, count);
        let r = self.rec.written_range(self.sm, span);
        if let Ok(w) = r {
            for (t, s) in &self.toks[i..i + count] {
                self.check_agrees(w, t.lo, s);
            }
        }
        self.show(r)
    }

    /// W4: the place agrees with `spelled_in` of a token at `at`.
    fn check_agrees(&self, w: Written, at: Loc, s: &str) {
        let inside = |l: Loc| {
            let (f, o) = self.sm.offset_of(l).unwrap();
            f == w.file && (w.lo..w.hi).contains(&o)
        };
        let got = self.rec.spelled_in(self.sm, at);
        let ok = match (w.place, got) {
            (Place::File, SpelledIn::File(l)) | (Place::Arg { .. }, SpelledIn::Arg(l)) => inside(l),
            (Place::Body { def, .. }, SpelledIn::Body(d, l)) => d == def && inside(l),
            _ => false,
        };
        assert!(ok, "{s}: {:?} vs {got:?}", w.place);
    }

    fn name(&self, d: kiln_pp::DefIx) -> &str {
        self.interner.as_str(self.rec.def(d).def.name())
    }

    fn show(&self, r: Result<Written, NoWritten>) -> String {
        let w = match r {
            Ok(w) => w,
            Err(e) => return format!("{e:?}"),
        };
        let text = &self.sm.text(w.file)[w.lo as usize..w.hi as usize];
        match w.place {
            Place::File => format!("file `{text}`"),
            Place::Arg { exp, arg } => {
                let name = self.name(self.rec.exp(exp).def);
                format!("arg {arg} of {name}#{} `{text}`", exp.index())
            }
            Place::Body { def, toks: (a, b) } => {
                format!("body {a}..{b} of {} `{text}`", self.name(def))
            }
        }
    }

    /// `editable_file_range` of the span, as text.
    fn editable(&self, first: &str, nth: usize, count: usize) -> Option<&str> {
        let (_, span) = self.span(first, nth, count);
        let (f, lo, hi) = self.sm.editable_file_range(span)?;
        Some(&self.sm.text(f)[lo as usize..hi as usize])
    }
}

/// [cpp.stringize]: KR4 case 1. The argument's tokens are written in its
/// text, the body token in the replacement list, the string is made.
#[test]
fn kr4_case_1_check() {
    let src = "#define CHECK(c) ((c) ? 0 : fail(#c))\nCHECK(L::ok(x));\n";
    with_record(src, |r| {
        assert_eq!(r.written("L", 0, 3), "arg 0 of CHECK#0 `L::ok`");
        assert_eq!(r.written("L", 0, 6), "arg 0 of CHECK#0 `L::ok(x)`");
        assert_eq!(r.editable("L", 0, 3), Some("L::ok"));
        assert_eq!(r.written("fail", 0, 1), "body 7..7 of CHECK `fail`");
        assert_eq!(r.written("\"L::ok(x)\"", 0, 1), "Made");
        // The bytes `fail(#c)` hold a `#` operation.
        assert_eq!(r.written("fail", 0, 4), "Made");
        // `(c)`: a parameter between body tokens.
        assert_eq!(r.written("(", 1, 8), "Mixed");
    });
}

/// [cpp.subst]: KR4 case 2. Either use of the argument is the argument's
/// text; the whole expansion is not written in one place.
#[test]
fn kr4_case_2_twice() {
    let src = "#define TWICE(x) x + x\nint r = TWICE(L::v);\n";
    with_record(src, |r| {
        assert_eq!(r.written("L", 0, 3), "arg 0 of TWICE#0 `L::v`");
        assert_eq!(r.written("L", 1, 3), "arg 0 of TWICE#0 `L::v`");
        assert_eq!(r.written("+", 0, 1), "body 1..1 of TWICE `+`");
        assert_eq!(r.written("L", 0, 7), "Mixed");
        // editable_file_range rule 3 gives the invocation instead.
        assert_eq!(r.editable("L", 0, 7), Some("TWICE(L::v)"));
    });
}

/// [cpp.replace]: KR4 case 3. Every expansion's body tokens are the same
/// bytes of the one definition.
#[test]
fn kr4_case_3_one_definition() {
    let src = "#define LOG(m) L::log(m)\nLOG(1); LOG(2); LOG(3);\n";
    with_record(src, |r| {
        for n in 0..3 {
            assert_eq!(r.written("L", n, 3), "body 0..2 of LOG `L::log`");
            assert_eq!(r.written("(", n, 1), "body 3..3 of LOG `(`");
        }
        assert_eq!(r.written("2", 0, 1), "arg 0 of LOG#1 `2`");
        assert_eq!(r.written("L", 0, 4), "body 0..3 of LOG `L::log(`");
        assert_eq!(r.written("L", 0, 5), "Mixed");
    });
}

/// [cpp.subst]: KR4 case 4. Body tokens and two arguments, each in its
/// own place.
#[test]
fn kr4_case_4_declare() {
    let src = "#define DECLARE(ns, T) namespace ns { struct T; }\nDECLARE(L, Buf)\n";
    with_record(src, |r| {
        assert_eq!(r.written("namespace", 0, 1), "body 0..0 of DECLARE `namespace`");
        assert_eq!(r.written("L", 0, 1), "arg 0 of DECLARE#0 `L`");
        assert_eq!(r.written("Buf", 0, 1), "arg 1 of DECLARE#0 `Buf`");
        assert_eq!(r.written("{", 0, 2), "body 2..3 of DECLARE `{ struct`");
        assert_eq!(r.written("namespace", 0, 2), "Mixed");
    });
}

/// [cpp.concat]: KR4 case 5. The pasted token is made; the body tokens
/// after it are written.
#[test]
fn kr4_case_5_paste() {
    let src = "#define INIT(ns) ns##_init()\nINIT(L);\n";
    with_record(src, |r| {
        assert_eq!(r.written("L_init", 0, 1), "Made");
        assert_eq!(r.written("(", 0, 2), "body 3..4 of INIT `()`");
        assert_eq!(r.written("L_init", 0, 2), "Made");
    });
}

/// [cpp.stringize]: KR4 case 6. The string is made.
#[test]
fn kr4_case_6_stringize() {
    let src = "#define STR(x) #x\nconst char* s = STR(L::T);\n";
    with_record(src, |r| {
        assert_eq!(r.written("\"L::T\"", 0, 1), "Made");
    });
}

/// [cpp.subst]/1, [cpp.rescan]: KR4 case 13. The innermost invocation
/// written in the file whose argument holds the bytes.
#[test]
fn kr4_case_13_nested() {
    let src = "#define ID(x) x\nint v = ID(ID(L::v));\n";
    with_record(src, |r| {
        assert_eq!(r.written("L", 0, 3), "arg 0 of ID#1 `L::v`");
        assert_eq!(r.editable("L", 0, 3), Some("ID(ID(L::v))"));
    });
}

/// [cpp.rescan]: KR4 case 14. A name from a body invoking with arguments
/// written in the file.
#[test]
fn kr4_case_14_name_from_body() {
    let src = "#define F(x) x\n#define APPLY F\nint v = APPLY(L::v);\n";
    with_record(src, |r| {
        assert_eq!(r.written("L", 0, 3), "arg 0 of F#1 `L::v`");
    });
}

/// [cpp.subst]: a whole expansion that is one argument gives the
/// argument's bytes (`editable_file_range` gives the invocation).
#[test]
fn whole_expansion_argument() {
    let src = "#define ID(x) x\nint foo; int y = ID(foo);\n";
    with_record(src, |r| {
        assert_eq!(r.written("foo", 1, 1), "arg 0 of ID#0 `foo`");
        assert_eq!(r.editable("foo", 1, 1), Some("ID(foo)"));
        assert_eq!(r.written("foo", 0, 1), "file `foo`");
        assert_eq!(r.editable("foo", 0, 1), Some("foo"));
    });
}

/// [cpp.replace]: a name that is a whole replacement list.
#[test]
fn body_name() {
    let src = "#define M() a::b::c\nint v = M();\n";
    with_record(src, |r| {
        assert_eq!(r.written("a", 0, 5), "body 0..4 of M `a::b::c`");
        assert_eq!(r.written("b", 0, 3), "body 2..4 of M `b::c`");
    });
}

/// [lex.phases]/1.2: a name split by a line splice in a `#define`; the
/// splice's newline is part of the bytes.
#[test]
fn body_line_splice() {
    let src = "#define Q() alpha::be\\\nta + 1\nint v = Q();\n";
    with_record(src, |r| {
        assert_eq!(r.written("alpha", 0, 3), "body 0..2 of Q `alpha::be\\\nta`");
        assert_eq!(r.written("beta", 0, 1), "body 2..2 of Q `be\\\nta`");
    });
}

/// [cpp.replace]: an argument written in another macro's replacement list
/// is in that list.
#[test]
fn argument_in_a_body() {
    let src = "#define ID(x) x\n#define M ID(a::b) + 1\nint v = M;\n";
    with_record(src, |r| {
        assert_eq!(r.written("a", 0, 3), "body 2..4 of M `a::b`");
    });
}

/// W2 `Mixed`: tokens written in two places, or bytes holding an
/// invocation.
#[test]
fn refused_mixed() {
    let src = "\
#define M(T) legacy::T
#define NS a
#define ID(x) x
#define EMPTY
M(x) NS::f a::ID(b)::c d EMPTY e
";
    with_record(src, |r| {
        assert_eq!(r.written("legacy", 0, 3), "Mixed");
        assert_eq!(r.written("legacy", 0, 2), "body 0..1 of M `legacy::`");
        assert_eq!(r.written("a", 0, 3), "Mixed");
        assert_eq!(r.written("a", 1, 5), "Mixed");
        assert_eq!(r.written("d", 0, 2), "Mixed");
        assert_eq!(r.written("b", 0, 1), "arg 0 of ID#2 `b`");
    });
}

/// W2 `Made`: a token in scratch space, a body range holding `#` or `##`.
#[test]
fn refused_made() {
    let src = "#define CAT(a, b) a ## b\n#define S(x) q #x r\nCAT(L, v) S(t) __LINE__\n";
    with_record(src, |r| {
        assert_eq!(r.written("Lv", 0, 1), "Made");
        assert_eq!(r.written("q", 0, 3), "Made");
        assert_eq!(r.written("q", 0, 1), "body 0..0 of S `q`");
        assert_eq!(r.written("3", 0, 1), "Made");
    });
}

/// `NotAFile`: a body token of a command-line definition.
#[test]
fn refused_not_a_file() {
    let src = "int v = NS::f;\n";
    with_opts(
        src,
        |o| o.defines.push(("NS".to_owned(), Some("L".to_owned()))),
        |r| {
            assert_eq!(r.written("L", 0, 1), "NotAFile");
            assert_eq!(r.written("L", 0, 3), "Mixed");
            assert_eq!(r.written("f", 0, 1), "file `f`");
        },
    );
}

/// `Directive`: bytes holding a directive line; a replacement-list range
/// holding a newline that is not a splice; a span on a directive line.
#[test]
fn refused_directive() {
    let src = "\
#define F(x) x
#define B() a /*
*/ ::b
int v = a::
#if 1
w;
#endif
int u = B();
#if F(k) + k
#endif
";
    with_record(src, |r| {
        assert_eq!(r.written("a", 0, 3), "Directive");
        assert_eq!(r.written("a", 0, 2), "file `a::`");
        assert_eq!(r.written("a", 1, 3), "Directive");
        assert_eq!(r.written("::", 1, 2), "body 1..2 of B `::b`");
        // `k` of `#if F(k)`: the argument of an expansion in a directive,
        // and the file token on the directive line.
        let (sm, rec) = (r.sm, r.rec);
        let e = rec.exps().iter().position(|x| r.name(x.def) == "F").unwrap();
        let k = rec.args(kiln_pp::ExpIx::from_index(e)).next().unwrap().toks[0];
        assert_eq!(r.show(rec.written_range(sm, Span::new(k, k.with_offset(1)))), "Directive");
        let at = sm.loc(sm.offset_of(k).unwrap().0, src.rfind("k\n").unwrap() as u32);
        assert_eq!(r.show(rec.written_range(sm, Span::new(at, at.with_offset(1)))), "Directive");
    });
}

/// `Regrouped`: an argument of an invocation whose arguments error
/// recovery regrouped ([cpp.replace]/4).
#[test]
fn refused_regrouped() {
    let src = "#define ID(x) x\nauto v = ID(A{1, 2});\n";
    with_record(src, |r| {
        assert_eq!(r.written("A", 0, 1), "Regrouped");
    });
}

/// `Unknown`: an empty or invalid span, a `Structure` record.
#[test]
fn refused_unknown() {
    let src = "int v;\n";
    with_record(src, |r| {
        let (_, span) = r.span("v", 0, 1);
        assert_eq!(r.show(r.rec.written_range(r.sm, Span::empty(span.lo))), "Unknown");
        assert_eq!(r.show(r.rec.written_range(r.sm, Span::new(Loc::INVALID, span.hi))), "Unknown");
        assert_eq!(r.show(r.rec.written_range(r.sm, Span::new(span.hi, span.lo))), "Unknown");
        assert_eq!(r.written("v", 0, 1), "file `v`");
    });
    with_opts(
        src,
        |o| o.pp_record_scope = PpRecordScope::Structure,
        |r| assert_eq!(r.written("v", 0, 1), "Unknown"),
    );
}

/// The name index is counted in `bytes()` once built.
#[test]
fn index_counted() {
    let src = "#define ID(x) x\nint v = ID(ID(L::v));\n";
    with_record(src, |r| {
        let before = r.rec.bytes();
        assert_eq!(r.written("L", 0, 3), "arg 0 of ID#1 `L::v`");
        assert!(r.rec.bytes() > before);
    });
}

/// A span at `needle` in the main file (not a token the parser got).
fn bytes_span(r: &Run<'_>, src: &str, needle: &str) -> Span {
    let f = r.sm.offset_of(r.toks[0].0.lo).unwrap().0;
    let at = r.sm.loc(f, src.find(needle).unwrap() as u32);
    Span::new(at, at.with_offset(needle.len() as u32))
}

/// `Directive`: a directive line the lexer starts after a literal continued
/// by a splice with blanks after its `\`, or by a CR LF splice, and after a
/// lone CR (all line terminators the lexer reads).
#[test]
fn directive_after_literal_splice_and_cr() {
    let src = "int f(const char*, int);\nint c;\nint v = f(\"a\\ \nb\"\n#define Q 1\n, c);\n";
    with_record(src, |r| assert_eq!(r.written("f", 1, 6), "Directive"));
    let src =
        "int f(const char*, int);\r\nint c;\r\nint v = f(\"a\\\r\nb\"\r\n#define Q 1\r\n, c);\r\n";
    with_record(src, |r| {
        assert_eq!(r.written("f", 1, 6), "Directive");
        assert_eq!(r.written("c", 1, 1), "file `c`");
    });
    let src = "int v = a::\r#define Q 1\rb;\r";
    with_record(src, |r| {
        assert_eq!(r.written("a", 0, 3), "Directive");
        assert_eq!(r.written("a", 0, 2), "file `a::`");
    });
}

/// `Directive`: a span on a directive line whose `#` follows a block
/// comment begun on an earlier line, or a lone CR.
#[test]
fn directive_line_after_comment_and_cr() {
    for src in ["/*\n*/ #ifdef FOO\n#endif\nint x;\n", "int a;\r#ifdef FOO\r#endif\rint x;\r"] {
        with_record(src, |r| {
            let foo = bytes_span(r, src, "FOO");
            assert_eq!(r.show(r.rec.written_range(r.sm, foo)), "Directive");
            assert_eq!(r.written("x", 0, 1), "file `x`");
        });
    }
}

/// The directive-line scan against the constructs that carry or end a
/// line: a raw string literal holding newlines and a `#` (its C reading
/// is followed too), a line comment ending in a splice, a `%:` directive,
/// a CR in a block comment, a splice right before `#`, prefixed literals.
#[test]
fn directive_lines_adversarial() {
    let src = "const char* s = R\"(\n#define Q\n)\"; int a = b::c;\n";
    with_record(src, |r| {
        assert_eq!(r.written("b", 0, 3), "file `b::c`");
        // In C, `"(` is a literal to the line's end and the `#define` is
        // a directive: refused.
        assert_eq!(r.written("const", 0, 6), "Directive");
    });
    let src = "int a = 1; // c \\\n#define Q 1\nint v = Q;\n";
    with_record(src, |r| {
        assert_eq!(r.written("a", 0, 6), "file `a = 1; // c \\\n#define Q 1\nint v`");
        assert_eq!(r.written("Q", 0, 1), "file `Q`");
    });
    let src = "int a = b\n%:define Q 1\n+ c;\n";
    with_record(src, |r| assert_eq!(r.written("b", 0, 3), "Directive"));
    let src = "int a = b /*\r#define Q\r*/ + c;\r";
    with_record(src, |r| assert_eq!(r.written("b", 0, 3), "file `b /*\r#define Q\r*/ + c`"));
    let src = "int a = b \\\n#define + c;\n";
    with_record(src, |r| assert_eq!(r.written("b", 0, 5), "file `b \\\n#define + c`"));
    let src = "auto s = {u8\"x\", L\"y\", u'z', U\"w\"\n#define Q\n};\n";
    with_record(src, |r| {
        assert_eq!(r.written("u8\"x\"", 0, 7), "file `u8\"x\", L\"y\", u'z', U\"w\"`");
        assert_eq!(r.written("u8\"x\"", 0, 8), "Directive");
    });
}

/// W2 `Made` before `Mixed`: a token of the span in scratch space made by
/// an invocation written inside the bytes (in the file, in a body), or
/// wholly between the invocations holding the ends; not one made outside
/// the span.
#[test]
fn made_before_mixed() {
    let src = "int a, b;\nint v[] = {a, __LINE__, b};\n";
    with_record(src, |r| assert_eq!(r.written("a", 1, 5), "Made"));
    let src = "\
#define CAT(a, b) a ## b
#define N a::CAT(x,y)::c
#define M a
#define P CAT(x,y) a
int v = a::CAT(x,y)::c + N;
int w[] = {M, __LINE__, b};
int u[] = {P, b};
";
    with_record(src, |r| {
        assert_eq!(r.written("a", 0, 5), "Made");
        assert_eq!(r.written("a", 1, 5), "Made");
        assert_eq!(r.written("a", 1, 2), "body 0..1 of N `a::`");
        assert_eq!(r.written("a", 2, 5), "Made");
        assert_eq!(r.written("a", 3, 3), "Mixed");
    });
}
