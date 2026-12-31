//! Written ranges of the preprocessing record (spec/pp.md "Written
//! ranges", WP-4966): the bytes a token span is written as and their place
//! (file text, an argument's text, a replacement list), or the reason
//! there are none ([cpp.replace], [cpp.subst], [cpp.stringize],
//! [cpp.concat], [cpp.rescan], [lex.phases]/1.2).

mod common;

use common::PREDEFINES;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std, TokKind, skip_line_splices};
use kiln_pp::{
    MemoryResolver, NoWritten, Place, PpOptions, PpRecord, PpRecordScope, Preprocessor,
    RecordCarry, SpelledIn, Written,
};
use kiln_snap::{Reader, Writer, from_bytes, to_bytes};
use kiln_source::{ExpansionKind, Loc, SourceManager, Span};

/// One run's record, the same record encoded and decoded by its snapshot
/// encoding (every answer is checked to agree with the live one), and the
/// tokens the parser got, `(span, spelling)`.
struct Run<'a> {
    sm: &'a SourceManager,
    interner: &'a Interner,
    rec: &'a PpRecord,
    dec: PpRecord,
    toks: &'a [(Span, String)],
}

/// `rec` encoded and decoded.
fn decoded(rec: &PpRecord) -> PpRecord {
    from_bytes(&to_bytes(rec)).expect("the record decodes")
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
    let toks = tokens(&sm, &mut pp);
    let rec = pp.record().expect("recording is on");
    f(&Run { sm: &sm, interner: &interner, rec, dec: decoded(rec), toks: &toks })
}

/// The tokens to the end of the main file, `(span, spelling)`.
fn tokens(sm: &SourceManager, pp: &mut Preprocessor<'_, '_>) -> Vec<(Span, String)> {
    let mut toks = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            return toks;
        }
        toks.push((t.span, kiln_lex::spelling(sm, &t, pp.lex_options()).into_owned()));
    }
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
        let r = self.query(span);
        if let Ok(w) = r {
            for (t, s) in &self.toks[i..i + count] {
                self.check_agrees(w, t.lo, s);
            }
        }
        self.show(r)
    }

    /// The written range of `span`, which the decoded record gives too.
    fn query(&self, span: Span) -> Result<Written, NoWritten> {
        let r = self.rec.written_range(self.sm, span);
        assert_eq!(self.dec.written_range(self.sm, span), r, "decoded record, {span:?}");
        r
    }

    /// Every span of the run's tokens (`first..=last`) has the same written
    /// range in the decoded record as in the live one.
    fn every_span_decodes(&self) {
        for i in 0..self.toks.len() {
            for j in i..self.toks.len() {
                let _ = self.query(Span::new(self.toks[i].0.lo, self.toks[j].0.hi));
            }
        }
    }

    /// W4: the place agrees with `spelled_in` of a token at `at`, or (for
    /// `File` and `Arg`) the token comes from an invocation the bytes take
    /// in: stepping out of its expansions (an argument to where it is
    /// written, a replacement list to its invocation) reaches the bytes.
    fn check_agrees(&self, w: Written, at: Loc, s: &str) {
        // A token's location is at the line splices directly before it.
        let inside = |l: Loc| {
            self.sm.offset_of(l).is_some_and(|(f, o)| {
                let first = skip_line_splices(self.sm.text(f), o as usize, false);
                f == w.file && (w.lo as usize..w.hi as usize).contains(&first)
            })
        };
        let got = self.rec.spelled_in(self.sm, at);
        let ok = match (w.place, got) {
            (Place::File, SpelledIn::File(l)) | (Place::Arg { .. }, SpelledIn::Arg(l))
                if inside(l) =>
            {
                true
            }
            (Place::File | Place::Arg { .. }, _) => {
                let mut l = at;
                while l.is_macro() && !inside(l) {
                    let info = self.sm.expansion_info(l).unwrap();
                    l = match info.kind {
                        ExpansionKind::MacroArg => self.sm.immediate_spelling_loc(l),
                        _ => info.expansion.lo,
                    };
                }
                inside(l)
            }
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
        // The bytes `fail(#c)` hold a `#` operation; no end is made.
        assert_eq!(r.written("fail", 0, 4), "Mixed");
        // `(c)`: a parameter between body tokens.
        assert_eq!(r.written("(", 1, 8), "Mixed");
    });
}

/// [cpp.subst]: KR4 case 2. Either use of the argument is the argument's
/// text; the whole expansion is the invocation's bytes (W1 `File` by
/// `editable_file_range` rule 3).
#[test]
fn kr4_case_2_twice() {
    let src = "#define TWICE(x) x + x\nint r = TWICE(L::v);\n";
    with_record(src, |r| {
        assert_eq!(r.written("L", 0, 3), "arg 0 of TWICE#0 `L::v`");
        assert_eq!(r.written("L", 1, 3), "arg 0 of TWICE#0 `L::v`");
        assert_eq!(r.written("+", 0, 1), "body 1..1 of TWICE `+`");
        assert_eq!(r.written("L", 0, 7), "file `TWICE(L::v)`");
        assert_eq!(r.editable("L", 0, 7), Some("TWICE(L::v)"));
        // Part of the expansion: one use and a body token.
        assert_eq!(r.written("L", 0, 4), "Mixed");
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

/// [cpp.stringize]: KR4 case 6. The string is made: `Made` when it is not
/// a whole expansion; as one, the invocation's bytes.
#[test]
fn kr4_case_6_stringize() {
    let src = "#define STR(x) #x\n#define STRB(x) #x \"!\"\nauto s = STR(L::T), t = STRB(L::T);\n";
    with_record(src, |r| {
        assert_eq!(r.written("\"L::T\"", 0, 1), "file `STR(L::T)`");
        assert_eq!(r.written("\"L::T\"", 1, 1), "Made");
        assert_eq!(r.written("\"L::T\"", 1, 2), "file `STRB(L::T)`");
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

/// W1, W2 `Mixed`: bytes taking in whole invocations are `File`; tokens
/// written in two places that no file bytes stand for are `Mixed`.
#[test]
fn refused_mixed() {
    let src = "\
#define M(T) legacy::T::f
#define NS a
#define ID(x) x
#define EMPTY
#define NS2 a::b
M(x) NS::f a::ID(b)::c d EMPTY e NS2::g
";
    with_record(src, |r| {
        assert_eq!(r.written("legacy", 0, 3), "Mixed");
        assert_eq!(r.written("legacy", 0, 5), "file `M(x)`");
        assert_eq!(r.written("legacy", 0, 2), "body 0..1 of M `legacy::`");
        assert_eq!(r.written("a", 0, 3), "file `NS::f`");
        assert_eq!(r.written("a", 1, 5), "file `a::ID(b)::c`");
        assert_eq!(r.written("d", 0, 2), "file `d EMPTY e`");
        assert_eq!(r.written("b", 0, 1), "arg 0 of ID#2 `b`");
        // Part of `NS2`'s expansion and file text.
        assert_eq!(r.written("b", 1, 3), "Mixed");
    });
}

/// W1: file bytes taking in a whole invocation are `File`.
#[test]
fn file_bytes_with_an_invocation() {
    let src = "#define ONE 1\nint v = 2 + ONE + 4;\n";
    with_record(src, |r| {
        assert_eq!(r.written("2", 0, 5), "file `2 + ONE + 4`");
        // Where it is written first: the replacement list.
        assert_eq!(r.written("1", 0, 1), "body 0..0 of ONE `1`");
        assert_eq!(r.written("+", 0, 2), "file `+ ONE`");
    });
}

/// W3: an invocation written inside an argument. The bytes of its result
/// are in the outer invocation's argument; a token of its own argument is
/// in its argument (whatever the body around it).
#[test]
fn nested_invocation_in_an_argument() {
    let src = "#define F(x) (x)\n#define G(x) x\nint m; int v = F(F(m) * 4) + G(G(m) * 4);\n";
    with_record(src, |r| {
        assert_eq!(r.written("m", 1, 1), "arg 0 of F#1 `m`");
        assert_eq!(r.written("(", 1, 3), "arg 0 of F#0 `F(m)`");
        assert_eq!(r.written("(", 1, 5), "arg 0 of F#0 `F(m) * 4`");
        assert_eq!(r.written("(", 0, 7), "file `F(F(m) * 4)`");
        assert_eq!(r.written("m", 2, 1), "arg 0 of G#3 `m`");
        // The whole outer expansion is its argument (F9).
        assert_eq!(r.written("m", 2, 3), "arg 0 of G#2 `G(m) * 4`");
    });
}

/// W2 `Made`: an end in scratch space where no file bytes stand for the
/// span; a whole expansion is the invocation's bytes.
#[test]
fn refused_made() {
    let src = "\
#define CAT(a, b) a ## b
#define S(x) q #x r
#define LN __LINE__ + 1
CAT(L, v) S(t) __LINE__ LN
";
    with_record(src, |r| {
        assert_eq!(r.written("Lv", 0, 1), "Made");
        assert_eq!(r.written("q", 0, 3), "file `S(t)`");
        assert_eq!(r.written("q", 0, 1), "body 0..0 of S `q`");
        assert_eq!(r.written("\"t\"", 0, 1), "Made");
        assert_eq!(r.written("\"t\"", 0, 2), "Made");
        assert_eq!(r.written("q", 0, 2), "Made");
        assert_eq!(r.written("4", 0, 1), "file `__LINE__`");
        assert_eq!(r.written("4", 1, 1), "Made");
        assert_eq!(r.written("4", 1, 3), "file `LN`");
    });
}

/// `NotAFile`: a body token of a command-line definition (the whole
/// expansion is the invocation's bytes).
#[test]
fn refused_not_a_file() {
    let src = "int v = NS::f;\n";
    with_opts(
        src,
        |o| o.defines.push(("NS".to_owned(), Some("L Q".to_owned()))),
        |r| {
            assert_eq!(r.written("L", 0, 1), "NotAFile");
            assert_eq!(r.written("L", 0, 2), "file `NS`");
            assert_eq!(r.written("L", 0, 4), "file `NS::f`");
            assert_eq!(r.written("Q", 0, 3), "Mixed");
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
*/ ::b + 1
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
        assert_eq!(r.written("a", 1, 5), "file `B()`");
        // `k` of `#if F(k)`: the argument of an expansion in a directive,
        // and the file token on the directive line.
        let (sm, rec) = (r.sm, r.rec);
        let e = rec.exps().iter().position(|x| r.name(x.def) == "F").unwrap();
        let k = rec.args(kiln_pp::ExpIx::from_index(e)).next().unwrap().toks[0];
        assert_eq!(r.show(r.query(Span::new(k, k.with_offset(1)))), "Directive");
        let at = sm.loc(sm.offset_of(k).unwrap().0, src.rfind("k\n").unwrap() as u32);
        assert_eq!(r.show(r.query(Span::new(at, at.with_offset(1)))), "Directive");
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
        assert_eq!(r.show(r.query(Span::empty(span.lo))), "Unknown");
        assert_eq!(r.show(r.query(Span::new(Loc::INVALID, span.hi))), "Unknown");
        assert_eq!(r.show(r.query(Span::new(span.hi, span.lo))), "Unknown");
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
            assert_eq!(r.show(r.query(foo)), "Directive");
            assert_eq!(r.written("x", 0, 1), "file `x`");
        });
    }
}

/// The directives the preprocessor read, against the constructs that
/// carry or end a line: a raw string literal holding newlines and a `#`
/// (one token, no directive), a line comment ending in a splice, a `%:`
/// directive, a CR in a block comment, a splice right before `#`, prefixed
/// literals.
#[test]
fn directive_lines_adversarial() {
    let src = "const char* s = R\"(\n#define Q\n)\"; int a = b::c;\n";
    with_record(src, |r| {
        assert_eq!(r.written("b", 0, 3), "file `b::c`");
        assert_eq!(r.written("const", 0, 6), "file `const char* s = R\"(\n#define Q\n)\"`");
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

/// W1 and W2: a scratch-space token inside the span is no refusal when
/// file bytes take in the invocations making it (in the file, a whole
/// body); `Made` needs an end in scratch space, else `Mixed`.
#[test]
fn made_ends_only() {
    let src = "int a, b;\nint v[] = {a, __LINE__, b};\n";
    with_record(src, |r| assert_eq!(r.written("a", 1, 5), "file `a, __LINE__, b`"));
    let src = "\
#define CAT(a, b) a ## b
#define N a::CAT(x,y)::c
#define M a
#define P CAT(x,y) a
#define R a CAT(x,y) b + 1
int v = a::CAT(x,y)::c + N;
int w[] = {M, __LINE__, b};
int u[] = {P, b};
int t[] = {R};
";
    with_record(src, |r| {
        assert_eq!(r.written("a", 0, 5), "file `a::CAT(x,y)::c`");
        assert_eq!(r.written("a", 1, 5), "file `N`");
        assert_eq!(r.written("a", 1, 2), "body 0..1 of N `a::`");
        assert_eq!(r.written("a", 1, 3), "Made");
        assert_eq!(r.written("a", 2, 5), "file `M, __LINE__, b`");
        assert_eq!(r.written("a", 3, 3), "Mixed");
        assert_eq!(r.written("a", 4, 3), "Mixed");
    });
}

/// `Directive`: white space the lexer skips before a `#` keeps the line
/// start, a non-breaking space written as itself or as a universal
/// character name in each spelling ([lex.charset]).
#[test]
fn directive_after_unicode_white_space() {
    for ws in ["\u{a0}", "\\U000000A0", "\\u{a0}", "\\N{NO-BREAK SPACE}"] {
        let src = format!("int a = b\n{ws}#define Q 1\n+ c;\n");
        with_record(&src, |r| {
            assert_eq!(r.toks[r.find("b", 0) + 1].1, "+", "{ws:?}: the `#define` is a directive");
            assert_eq!(r.written("b", 0, 3), "Directive", "{ws:?}");
            assert_eq!(r.written("c", 0, 1), "file `c`", "{ws:?}");
        });
    }
}

/// A `??/` in a comment changes nothing (no trigraph is read there).
#[test]
fn trigraph_in_a_comment() {
    for src in ["/* a ??/ */ int x;\n", "// a ??/ b\nint x;\n"] {
        with_record(src, |r| assert_eq!(r.written("x", 0, 1), "file `x`", "{src:?}"));
    }
}

/// `Directive`: the bytes of a skipped group, and of the directives in it,
/// are a directive's (no token of them is output).
#[test]
fn skipped_group_bytes() {
    let src =
        "int a = b\n#if 0\nint z;\n#define Q\n#endif\n+ c;\n#if 1\nint d;\n#else\ny\n#endif\n";
    with_record(src, |r| {
        assert_eq!(r.written("b", 0, 3), "Directive");
        assert_eq!(r.written("c", 0, 1), "file `c`");
        assert_eq!(r.written("d", 0, 1), "file `d`");
        for needle in ["z;", "Q", "y"] {
            let at = bytes_span(r, src, needle);
            assert_eq!(r.show(r.query(at)), "Directive", "{needle}");
        }
    });
}

/// A directive's bytes run from the start of its line through its line
/// terminator: the lines before and after it are file text, and a span
/// ending before the line's terminator or starting after it does not meet
/// it (replacing it removes or joins no directive line).
#[test]
fn directive_line_bounds() {
    let src = "int v = a;\n  /* c */ #define Q 1\nint w = b;\n#define R";
    with_record(src, |r| {
        assert_eq!(r.written("a", 0, 2), "file `a;`");
        assert_eq!(r.written("int", 1, 1), "file `int`");
        assert_eq!(r.written("b", 0, 2), "file `b;`");
        assert_eq!(r.written("a", 0, 4), "Directive");
        for needle in ["  /* c", "c */", "\nint w"] {
            let at = bytes_span(r, src, needle);
            assert_eq!(r.show(r.query(at)), "Directive", "{needle:?}");
        }
    });
}

/// W1, W2: invocations taken in whole are part of the file bytes, also
/// when they made (or made and dropped) tokens in scratch space; a span
/// ending in scratch space no file bytes stand for is `Made`.
#[test]
fn scratch_tokens_in_whole_invocations() {
    let src = "\
#define K(x) 0
#define USE(x) K(x)
#define CAT(a, b) a ## b
#define DROP(x)
#define N a, USE(__LINE__), b
int a, b, xy;
int v[] = {a, USE(__LINE__), b};
int w[] = {a, USE(CAT(x,y)), b};
int u[] = {N};
int t[] = {a, DROP(__LINE__), b};
";
    with_record(src, |r| {
        assert_eq!(r.written("a", 1, 5), "file `a, USE(__LINE__), b`");
        assert_eq!(r.written("a", 2, 5), "file `a, USE(CAT(x,y)), b`");
        assert_eq!(r.written("a", 3, 5), "file `N`");
        assert_eq!(r.written("a", 4, 4), "file `a, DROP(__LINE__), b`");
    });
    let src = "\
#define CAT(a, b) a ## b
#define Q a CAT(x,y)
#define P CAT(x,y) a
int a, b, xy;
int w[] = {Q, b};
int u[] = {b, P};
";
    with_record(src, |r| {
        assert_eq!(r.written("a", 1, 4), "file `Q, b`");
        assert_eq!(r.written("b", 2, 4), "file `b, P`");
        assert_eq!(r.written("b", 2, 3), "Made");
        assert_eq!(r.written("a", 1, 1), "body 0..0 of Q `a`");
    });
}

/// A PCH snapshot carries the directive bytes: a span in the prefix that
/// meets a directive is `Directive`, one that does not is `Unknown` (a
/// restored prefix has no written range), and the main file read after
/// the restore is answered as usual.
#[test]
fn directive_bytes_carried_by_a_snapshot() {
    let opts = || {
        let mut o = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut o.predefines);
        o.main_is_header = true;
        o.pp_record = true;
        o
    };
    let interner = Interner::new();
    let sm = SourceManager::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts());
    pp.set_include_resolver(Box::new(MemoryResolver::new()));
    let prefix = "int a = b\n#define Q 1\n+ c;\nint d;\n";
    pp.enter_main_file(sm.add_virtual("prefix.h", prefix.to_owned()).unwrap());
    let mut toks = tokens(&sm, &mut pp);
    pp.end_main_file().unwrap();
    let mut we = Writer::new();
    engine.snap_put(&mut we).unwrap();
    let mut w = Writer::new();
    pp.snap_put(&mut w).unwrap();
    pp.snap_put_record(&mut w);
    let (snap_engine, snap_pp) = (we.into_bytes(), w.into_bytes());

    let interner: Interner = from_bytes(&to_bytes(&interner)).unwrap();
    let sm: SourceManager = from_bytes(&to_bytes(&sm)).unwrap();
    let mut engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    engine.snap_restore(&mut Reader::new(&snap_engine)).unwrap();
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts());
    pp.set_include_resolver(Box::new(MemoryResolver::new()));
    let mut r = Reader::new(&snap_pp);
    pp.snap_restore(&mut r).unwrap();
    assert_eq!(pp.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
    r.finish().unwrap();
    let main = sm.add_virtual("t.cpp", "int e = f\n#undef Q\n+ g; int h;\n".into()).unwrap();
    pp.enter_next_main_file(main).unwrap();
    toks.extend(tokens(&sm, &mut pp));
    let rec = pp.record().unwrap();
    let r = Run { sm: &sm, interner: &interner, rec, dec: decoded(rec), toks: &toks };
    assert_eq!(r.written("b", 0, 3), "Directive");
    // The carried record is complete (WP-5043): the prefix's span is not
    // `Unknown`; its virtual text cannot be verified after the restore.
    assert_eq!(r.written("d", 0, 1), "NotAFile");
    assert_eq!(r.written("f", 0, 3), "Directive");
    assert_eq!(r.written("h", 0, 1), "file `h`");
}

/// W1 step 2: a whole expansion of one argument gives the argument's bytes
/// also when they take in an invocation, as `ID(foo)` gives `foo`.
#[test]
fn whole_expansion_of_an_argument_with_an_invocation() {
    let src = "\
#define ID(x) x
#define ONE 1
#define CAT(a, b) a ## b
int a, z, xy, foo;
int v = ID(a + ONE) + ID(z + CAT(x,y)) + ID(foo) + ID(ID(foo));
";
    with_record(src, |r| {
        assert_eq!(r.written("a", 1, 3), "arg 0 of ID#0 `a + ONE`");
        // `editable_file_range` maps no paste result's end to its
        // invocation in the argument (rules 1-3 as they are), so the bytes
        // are the outer level's: the whole invocation.
        assert_eq!(r.written("z", 1, 3), "file `ID(z + CAT(x,y))`");
        assert_eq!(r.written("foo", 1, 1), "arg 0 of ID#4 `foo`");
        assert_eq!(r.written("foo", 2, 1), "arg 0 of ID#6 `foo`");
    });
}

/// W2 `Directive`: bytes taking in a `_Pragma` that ran (written there,
/// from a macro, in an argument): replacing them would drop the pragma
/// (here a `push_macro` whose `pop_macro` changes a later `X`). One in a
/// dropped argument never ran. A replacement-list range is `Mixed`.
#[test]
fn refused_pragma_ran() {
    let tail = "#undef X\n#define X 2\n#pragma pop_macro(\"X\")\nint w = X;\n";
    let head = "#define X 1\n#define PU _Pragma(\"push_macro(\\\"X\\\")\")\n\
                #define ID(x) x\n#define DROP(x)\nint a, b;\n";
    for (body, want, want_edit) in [
        ("int v[] = {a PU , b};\n", "Directive", None),
        ("int v[] = {a _Pragma(\"push_macro(\\\"X\\\")\") , b};\n", "Directive", None),
        ("int v[] = {ID(a _Pragma(\"push_macro(\\\"X\\\")\") + b)};\n", "Directive", None),
        (
            "int v[] = {a, DROP(_Pragma(\"push_macro(\\\"X\\\")\")) b};\n",
            "file `a, DROP(_Pragma(\"push_macro(\\\"X\\\")\")) b`",
            Some("a, DROP(_Pragma(\"push_macro(\\\"X\\\")\")) b"),
        ),
    ] {
        let src = format!("{head}{body}{tail}");
        with_record(&src, |r| {
            assert_eq!(r.written("a", 1, 3), want, "{body}");
            assert_eq!(r.editable("a", 1, 3), want_edit, "editable {body}");
            r.every_span_decodes();
        });
    }
    let src = "#define M a _Pragma(\"message(\\\"m\\\")\") , b + 1\nint a, b;\nint v[] = {M};\n";
    with_record(src, |r| {
        assert_eq!(r.written("a", 1, 3), "Mixed");
        assert_eq!(r.editable("a", 1, 3), None);
        assert_eq!(r.written("a", 1, 5), "Directive");
        assert_eq!(r.editable("a", 1, 5), None);
        r.every_span_decodes();
    });
}

/// W2 `Made`: bytes taking in a `__COUNTER__` that was expanded (written
/// there, from a macro, as the whole span, in an argument expanded and then
/// dropped): replacing them would change every later value. One in an
/// argument that is never expanded is not used. A replacement-list range
/// is `Mixed`.
#[test]
fn refused_counter_used() {
    let src = "\
#define NEXT __COUNTER__
#define K(x) 0
#define USE(x) K(x)
#define DROP(x)
#define M a, __COUNTER__, b + 1
int a, b;
int v[] = {a, __COUNTER__, b};
int u[] = {a, NEXT, b};
int t[] = {a, USE(__COUNTER__), b};
int q[] = {a, DROP(__COUNTER__) b};
int s[] = {M};
int w = __COUNTER__;
";
    with_record(src, |r| {
        assert_eq!(r.written("a", 1, 5), "Made");
        assert_eq!(r.editable("a", 1, 5), None);
        assert_eq!(r.written("0", 0, 1), "Made");
        assert_eq!(r.editable("0", 0, 1), None);
        assert_eq!(r.written("a", 2, 5), "Made");
        assert_eq!(r.editable("a", 2, 5), None);
        assert_eq!(r.written("1", 0, 1), "Made");
        assert_eq!(r.editable("1", 0, 1), None);
        assert_eq!(r.written("a", 3, 5), "Made");
        assert_eq!(r.editable("a", 3, 5), None);
        assert_eq!(r.editable("0", 1, 1), None);
        assert_eq!(r.written("a", 4, 3), "file `a, DROP(__COUNTER__) b`");
        assert_eq!(r.editable("a", 4, 3), Some("a, DROP(__COUNTER__) b"));
        assert_eq!(r.written("a", 5, 5), "Mixed");
        assert_eq!(r.editable("a", 5, 5), None);
        assert_eq!(r.written("a", 5, 7), "Made");
        assert_eq!(r.editable("a", 5, 7), None);
        // The values: 0, 1, 2 (`USE`), 3 (`M`), 4; none for `DROP`.
        assert_eq!(r.written("4", 0, 1), "Made");
        assert_eq!(r.editable("4", 0, 1), None);
        assert_eq!(r.written("w", 0, 1), "file `w`");
        assert_eq!(r.editable("w", 0, 1), Some("w"));
        assert_eq!(r.written("b", 1, 1), "file `b`");
        assert_eq!(r.editable("b", 1, 1), Some("b"));
        r.every_span_decodes();
    });
    // A tooling client's case: `(NEXT + 0)` is `Made` live and decoded, and
    // refused by `editable_file_range`.
    with_record("#define NEXT __COUNTER__\nint v = (NEXT + 0);\n", |r| {
        assert_eq!(r.written("(", 0, 5), "Made");
        assert_eq!(r.editable("(", 0, 5), None);
        r.every_span_decodes();
    });
}

/// W2 across a snapshot: a `__COUNTER__` expanded and a `_Pragma` that ran
/// in the prefix refuse every span taking them in after the record is
/// restored exactly as they do in the same compile without the snapshot,
/// and so do those of the main file after it.
#[test]
fn volatile_events_carried_by_a_snapshot() {
    let prefix = "\
#define NEXT __COUNTER__
#define X 1
#define PU _Pragma(\"push_macro(\\\"X\\\")\")
#define ID(x) x
int a, b;
int c = (NEXT + 0);
int d[] = {a, __COUNTER__, b};
int e[] = {a PU , b};
int f[] = {ID(a _Pragma(\"push_macro(\\\"X\\\")\") + b)};
int g = a + b;
";
    let main = "int h = (NEXT + 0);\nint i[] = {a PU , b};\nint j = a + b;\n";
    let opts = || {
        let mut o = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut o.predefines);
        o.main_is_header = true;
        o.pp_record = true;
        o
    };
    // The compile without the snapshot: the prefix, then the main file.
    let interner = Interner::new();
    let sm = SourceManager::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts());
    pp.set_include_resolver(Box::new(MemoryResolver::new()));
    pp.enter_main_file(sm.add_virtual("prefix.h", prefix.to_owned()).unwrap());
    let mut toks = tokens(&sm, &mut pp);
    let in_prefix = toks.len();
    pp.end_main_file().unwrap();
    let mut we = Writer::new();
    engine.snap_put(&mut we).unwrap();
    let mut w = Writer::new();
    pp.snap_put(&mut w).unwrap();
    pp.snap_put_record(&mut w);
    let (snap_engine, snap_pp) = (we.into_bytes(), w.into_bytes());
    let (snap_interner, snap_sm) = (to_bytes(&interner), to_bytes(&sm));
    let mf = sm.add_virtual("t.cpp", main.to_owned()).unwrap();
    pp.enter_next_main_file(mf).unwrap();
    toks.extend(tokens(&sm, &mut pp));
    let live = pp.record().unwrap();

    // The snapshot restored, then the main file.
    let interner2: Interner = from_bytes(&snap_interner).unwrap();
    let sm2: SourceManager = from_bytes(&snap_sm).unwrap();
    let mut engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
    engine2.snap_restore(&mut Reader::new(&snap_engine)).unwrap();
    let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, opts());
    pp2.set_include_resolver(Box::new(MemoryResolver::new()));
    let mut r = Reader::new(&snap_pp);
    pp2.snap_restore(&mut r).unwrap();
    assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
    r.finish().unwrap();
    let mf2 = sm2.add_virtual("t.cpp", main.to_owned()).unwrap();
    assert_eq!(mf2, mf);
    pp2.enter_next_main_file(mf2).unwrap();
    let main_toks = tokens(&sm2, &mut pp2);
    assert_eq!(main_toks[..], toks[toks.len() - main_toks.len()..]);
    let restored = pp2.record().unwrap();

    // Every span: the prefix's tokens are not lexed again, but their
    // locations are the same in the restored source manager. A span of
    // the prefix refused `Made` or `Directive` live is refused so after
    // the restore; any other may be `Unknown` there (W2), never more.
    let mut volatile = [0, 0];
    for i in 0..toks.len() {
        for j in i..toks.len() {
            let span = Span::new(toks[i].0.lo, toks[j].0.hi);
            let (got, want) = (restored.written_range(&sm2, span), live.written_range(&sm, span));
            let prefix = i < in_prefix;
            match want {
                Err(NoWritten::Made) if prefix => volatile[0] += 1,
                Err(NoWritten::Directive) if prefix => volatile[1] += 1,
                _ => {}
            }
            let unknown = !matches!(want, Err(NoWritten::Made | NoWritten::Directive))
                && prefix
                && got == Err(NoWritten::Unknown);
            assert!(got == want || unknown, "{span:?}: {got:?} restored, {want:?} live");
            assert_eq!(
                sm2.editable_file_range(span),
                sm.editable_file_range(span),
                "editable_file_range {span:?}"
            );
            if matches!(want, Err(NoWritten::Made | NoWritten::Directive)) {
                assert_eq!(sm.editable_file_range(span), None, "volatile editable {span:?}");
            }
        }
    }
    assert!(volatile[0] > 0 && volatile[1] > 0, "{volatile:?}");
    let run =
        Run { sm: &sm2, interner: &interner2, rec: restored, dec: decoded(restored), toks: &toks };
    assert_eq!(run.written("(", 0, 5), "Made");
    assert_eq!(run.written("a", 1, 5), "Made");
    assert_eq!(run.written("a", 2, 3), "Directive");
    assert_eq!(run.written("a", 3, 3), "Directive");
    // The prefix's virtual text cannot be verified after a restore (the
    // carried record is complete, WP-5043, so not `Unknown`).
    assert_eq!(run.written("a", 4, 3), "NotAFile");
    assert_eq!(run.written("(", 1, 5), "Made");
    assert_eq!(run.written("a", 5, 3), "Directive");
    assert_eq!(run.written("a", 6, 3), "file `a + b`");
}

/// A client keeps the record after the preprocessor: `take_record` gives
/// it, and the preprocessor has none afterwards.
#[test]
fn take_record_gives_the_record() {
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", "#define ONE 1\nint a = ONE;\n".to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.enter_main_file(main);
    let toks = tokens(&sm, &mut pp);
    let want = to_bytes(pp.record().unwrap());
    let rec: Box<PpRecord> = pp.take_record().expect("recording is on");
    assert!(pp.record().is_none());
    assert!(pp.take_record().is_none());
    drop(pp);
    assert_eq!(to_bytes(&*rec), want);
    let r = Run { sm: &sm, interner: &interner, rec: &rec, dec: decoded(&rec), toks: &toks };
    assert_eq!(r.written("1", 0, 1), "body 0..0 of ONE `1`");
}

/// WP-5022 ([cpp.concat], [cpp.subst], [cpp.rescan], spec/pp.md "Written
/// ranges"): qualifiers in token-pasting (`lib::X86::FEATURE_##E`),
/// argument-terminated (`case Intrinsic::ID:`), and forwarding/default
/// `.def`-include macros (`X86_FEATURE_COMPAT(E) -> X86_FEATURE(E) -> F(E)`).
/// Every qualifier component and the full qualifier span map to
/// `Place::Body { def, toks }`, never `Mixed` or `Made`, while the pasted
/// terminal is `Made` and the argument terminal is `Arg`.
#[test]
fn qualifiers_in_paste_and_forwarding_macros() {
    let def_file = "\
#ifndef X86_FEATURE_COMPAT
#define X86_FEATURE_COMPAT(E) X86_FEATURE(E)
#endif
X86_FEATURE_COMPAT(AVX),
X86_FEATURE(SSE),
#undef X86_FEATURE_COMPAT
#undef X86_FEATURE
";
    let main_src = "\
#define F(E) lib::X86::FEATURE_##E
#define G(ID) case Intrinsic::ID:
#define INTRINSIC_CASE(ID) G(ID)
#define WRAP(X) (X)
int direct = F(AVX);
int wrapped = WRAP(F(SSE));
switch (id) {
  G(add) break;
  INTRINSIC_CASE(sub) break;
}
#define X86_FEATURE(E) F(E)
const int table1[] = {
#include \"features.def\"
};
#define X86_FEATURE(E) F(E)
#define X86_FEATURE_COMPAT(E) X86_FEATURE(E)
const int table2[] = {
#include \"features.def\"
};
";
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", main_src.to_owned()).unwrap();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut opts = PpOptions::new(Std::Cxx26);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.pp_record = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.set_include_resolver(Box::new(MemoryResolver::new().with_header("features.def", def_file)));
    pp.enter_main_file(main);
    let toks = tokens(&sm, &mut pp);
    let rec = pp.record().expect("recording is on");
    let r = Run { sm: &sm, interner: &interner, rec, dec: decoded(rec), toks: &toks };

    // Six expansions of `F`: direct `F(AVX)`, argument-wrapped `WRAP(F(SSE))`,
    // and two `.def` inclusions (`X86_FEATURE_COMPAT(AVX)` + `X86_FEATURE(SSE)` each).
    for n in 0..6 {
        assert_eq!(r.written("lib", n, 1), "body 0..0 of F `lib`");
        assert_eq!(r.written("X86", n, 1), "body 2..2 of F `X86`");
        assert_eq!(r.written("lib", n, 3), "body 0..2 of F `lib::X86`");
        assert_eq!(r.written("lib", n, 4), "body 0..3 of F `lib::X86::`");
        // Including the pasted terminal ends in scratch space -> `Made`.
        assert_eq!(r.written("lib", n, 5), "Made");
    }
    for n in 0..3 {
        assert_eq!(r.written("FEATURE_AVX", n, 1), "Made");
        assert_eq!(r.written("FEATURE_SSE", n, 1), "Made");
    }

    // Two expansions of `G`: direct `G(add)` and forwarded `INTRINSIC_CASE(sub)`.
    for n in 0..2 {
        assert_eq!(r.written("Intrinsic", n, 1), "body 1..1 of G `Intrinsic`");
        assert_eq!(r.written("Intrinsic", n, 2), "body 1..2 of G `Intrinsic::`");
        assert_eq!(r.written("case", n, 3), "body 0..2 of G `case Intrinsic::`");
        // Qualifier body tokens + argument terminal -> `Mixed`.
        assert_eq!(r.written("Intrinsic", n, 3), "Mixed");
    }
    // Argument terminals resolve to the innermost file-written invocation's arg.
    let add_w = r.written("add", 0, 1);
    assert!(add_w.starts_with("arg 0 of G#") && add_w.ends_with(" `add`"), "{add_w}");
    let sub_w = r.written("sub", 0, 1);
    assert!(sub_w.starts_with("arg 0 of INTRINSIC_CASE#") && sub_w.ends_with(" `sub`"), "{sub_w}");
    // Whole expansion of `G(add)` and `INTRINSIC_CASE(sub)` map to their calls.
    assert_eq!(r.written("case", 0, 5), "file `G(add)`");
    assert_eq!(r.written("case", 1, 5), "file `INTRINSIC_CASE(sub)`");

    r.every_span_decodes();
}

/// Helper: locate the `DefIx` of macro `name` in `rec` (last definition with
/// that name).
fn find_def(rec: &PpRecord, interner: &Interner, name: &str) -> kiln_pp::DefIx {
    rec.defs()
        .iter()
        .enumerate()
        .rev()
        .find(|(_, d)| interner.as_str(d.def.name()) == name)
        .map_or_else(
            || panic!("no macro definition named {name}"),
            |(i, _)| kiln_pp::DefIx::from_index(i),
        )
}

/// spec/pp.md "Written ranges" (WP-5023): `PpRecord::body_tokens` returns the
/// inclusive replacement-list byte span for object-like and function-like
/// macros, line continuations (between and within tokens, LF and CRLF),
/// `#` / `##` / parameter / `__VA_OPT__` tokens, out-of-range and non-file
/// refusals (`None`), decoded parity, `Structure` scope, and agreement with
/// `written_range` without changing `written_range`'s own refusals.
#[test]
fn body_tokens_covers_object_function_continuations_ops_bounds_and_non_file() {
    let src = concat!(
        "#define EMPTY\n",
        "#define OBJ alpha::beta + 42\n",
        "#define FN(a, b) lib::X86::a + b\n",
        "#define CONT(x) a::\\\n",
        "  be\\\r\n",
        "ta + \\\n",
        "  x\n",
        "#define OPS(a, b) #a ## _mid ## b\n",
        "#define DIGRAPH(x) %:x %:%: y\n",
        "#define VOPT(a, ...) a __VA_OPT__(+ __VA_ARGS__)\n",
        "int v1 = OBJ;\n",
        "int v2 = FN(1, 2);\n",
        "int v3 = CONT(3);\n",
        "const char *v4 = OPS(hello, world);\n",
        "int v5 = VOPT(1, 2);\n",
        "int v6 = __LINE__;\n",
    );
    with_opts(
        src,
        |o| {
            o.defines.push(("CLI_DEF".to_owned(), Some("1 + 2".to_owned())));
        },
        |r| {
            let text = |w: Written| &r.sm.text(w.file)[w.lo as usize..w.hi as usize];
            let check = |def: kiln_pp::DefIx, first: u32, last: u32, want: &str| {
                let w = r
                    .rec
                    .body_tokens(r.sm, def, first, last)
                    .unwrap_or_else(|| panic!("expected Some for {def:?} {first}..={last}"));
                assert_eq!(r.dec.body_tokens(r.sm, def, first, last), Some(w));
                assert_eq!(w.place, Place::Body { def, toks: (first, last) });
                assert_eq!(text(w), want);
            };

            // Object-like macro: `alpha`, `::`, `beta`, `+`, `42` (indices 0..=4).
            let obj = find_def(r.rec, r.interner, "OBJ");
            check(obj, 0, 0, "alpha");
            check(obj, 0, 2, "alpha::beta");
            check(obj, 2, 4, "beta + 42");
            check(obj, 0, 4, "alpha::beta + 42");

            // Function-like macro: `lib`, `::`, `X86`, `::`, `a`, `+`, `b` (0..=6).
            let func = find_def(r.rec, r.interner, "FN");
            check(func, 0, 2, "lib::X86");
            check(func, 4, 4, "a");
            check(func, 0, 6, "lib::X86::a + b");

            // Line continuations (LF, CRLF, and within an identifier token):
            // `a`, `::`, `be\\\r\nta`, `+`, `x` (0..=4).
            let cont = find_def(r.rec, r.interner, "CONT");
            check(cont, 2, 2, "be\\\r\nta");
            check(cont, 0, 2, "a::\\\n  be\\\r\nta");
            check(cont, 0, 4, "a::\\\n  be\\\r\nta + \\\n  x");

            // `#` and `##` operators: `#`, `a`, `##`, `_mid`, `##`, `b` (0..=5).
            let ops = find_def(r.rec, r.interner, "OPS");
            check(ops, 0, 0, "#");
            check(ops, 0, 1, "#a");
            check(ops, 2, 2, "##");
            check(ops, 0, 5, "#a ## _mid ## b");

            // Digraph `#` / `##`: `%:`, `x`, `%:%:`, `y` (0..=3).
            let dig = find_def(r.rec, r.interner, "DIGRAPH");
            check(dig, 0, 1, "%:x");
            check(dig, 2, 2, "%:%:");
            check(dig, 0, 3, "%:x %:%: y");

            // Variadic `__VA_OPT__`: `a`, `__VA_OPT__`, `(`, `+`, `__VA_ARGS__`, `)` (0..=5).
            let vopt = find_def(r.rec, r.interner, "VOPT");
            check(vopt, 1, 5, "__VA_OPT__(+ __VA_ARGS__)");
            check(vopt, 0, 5, "a __VA_OPT__(+ __VA_ARGS__)");

            // Out-of-range and empty-body refusals (`None`).
            let empty = find_def(r.rec, r.interner, "EMPTY");
            assert_eq!(r.rec.body_tokens(r.sm, empty, 0, 0), None);
            assert_eq!(r.rec.body_tokens(r.sm, obj, 3, 2), None); // first > last
            assert_eq!(r.rec.body_tokens(r.sm, obj, 0, 5), None); // last == len
            assert_eq!(r.rec.body_tokens(r.sm, obj, 5, 5), None); // first == len
            assert_eq!(r.rec.body_tokens(r.sm, obj, 0, u32::MAX), None);
            let bad_def = kiln_pp::DefIx::from_index(r.rec.defs().len());
            assert_eq!(r.rec.body_tokens(r.sm, bad_def, 0, 0), None);
            assert_eq!(
                r.rec.body_tokens(r.sm, kiln_pp::DefIx::from_index(u32::MAX as usize), 0, 0),
                None
            );

            // Command-line (`-D`), predefine, and builtin definitions -> `None`.
            let cli = find_def(r.rec, r.interner, "CLI_DEF");
            assert_eq!(r.rec.body_tokens(r.sm, cli, 0, 0), None);
            let predef = find_def(r.rec, r.interner, "__STDC__");
            assert_eq!(r.rec.body_tokens(r.sm, predef, 0, 0), None);
            let builtin = find_def(r.rec, r.interner, "__LINE__");
            assert_eq!(r.rec.body_tokens(r.sm, builtin, 0, 0), None);

            // Existing `written_range` behaviour is unchanged, and every
            // `Place::Body` returned by `written_range` matches `body_tokens`.
            assert_eq!(r.written("alpha", 0, 3), "body 0..2 of OBJ `alpha::beta`");
            let (_, obj_span) = r.span("alpha", 0, 3);
            let w_obj = r.query(obj_span).unwrap();
            assert_eq!(r.rec.body_tokens(r.sm, obj, 0, 2), Some(w_obj));
            // `FN(1, 2)`: `lib::X86` is `Body`, `lib::X86::1` is `Mixed`.
            assert_eq!(r.written("lib", 0, 3), "body 0..2 of FN `lib::X86`");
            assert_eq!(r.written("lib", 0, 5), "Mixed");
        },
    );

    // `Structure` scope does not record definitions, so `body_tokens` returns `None`.
    with_opts(
        "#define S_MAC foo::bar\nint x = S_MAC;\n",
        |o| o.pp_record_scope = PpRecordScope::Structure,
        |r| {
            assert!(r.rec.defs().is_empty());
            assert_eq!(r.rec.body_tokens(r.sm, kiln_pp::DefIx::from_index(0), 0, 0), None);
        },
    );
}

/// spec/pp.md "Written ranges" (WP-5023): `PpRecord::body_tokens` works on
/// macros defined in a disk-backed snapshot-restored PCH prefix and agrees
/// byte-for-byte with the live compile, while refusing a virtual-only snapshot
/// prefix whose text has no current disk backing.
#[test]
fn body_tokens_survives_snapshot_prefix_restore() {
    struct TempDir(std::path::PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let dir =
        TempDir(std::env::temp_dir().join(format!("kiln-body-tokens-snap-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    std::fs::create_dir_all(&dir.0).unwrap();

    let prefix = concat!(
        "#define P_OBJ ns::val\n",
        "#define P_CONT(x) lib::\\\n",
        "  X86::x\n",
        "#define P_OPS(e) lib::FEATURE_##e\n",
        "#define P_SPLICE \\\nns::val\n",
        "#define P_TRIGRAPH ??/\nns::val\n",
    );
    let prefix_path = dir.0.join("prefix.h");
    std::fs::write(&prefix_path, prefix).unwrap();
    let main = "int a = P_OBJ;\nint b = P_CONT(z);\nint c = P_OPS(AVX);\n";
    let opts = || {
        let mut o = PpOptions::new(Std::Cxx26);
        PREDEFINES.clone_into(&mut o.predefines);
        o.main_is_header = true;
        o.pp_record = true;
        o.trigraphs = true;
        o
    };

    let interner = Interner::new();
    let sm = SourceManager::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts());
    pp.set_include_resolver(Box::new(MemoryResolver::new()));
    pp.enter_main_file(sm.load_file(&prefix_path).unwrap());
    let _ = tokens(&sm, &mut pp);
    pp.end_main_file().unwrap();
    let mut we = Writer::new();
    engine.snap_put(&mut we).unwrap();
    let mut w = Writer::new();
    pp.snap_put(&mut w).unwrap();
    pp.snap_put_record(&mut w);
    let (snap_engine, snap_pp) = (we.into_bytes(), w.into_bytes());
    let (snap_interner, snap_sm) = (to_bytes(&interner), to_bytes(&sm));
    let mf = sm.add_virtual("t.cpp", main.to_owned()).unwrap();
    pp.enter_next_main_file(mf).unwrap();
    let _ = tokens(&sm, &mut pp);
    let live = pp.record().unwrap();

    let interner2: Interner = from_bytes(&snap_interner).unwrap();
    let sm2: SourceManager = from_bytes(&snap_sm).unwrap();
    let mut engine2 = DiagEngine::new(&sm2, &DiagOptions::default(), MemorySink::new());
    engine2.snap_restore(&mut Reader::new(&snap_engine)).unwrap();
    let mut pp2 = Preprocessor::new(&sm2, &engine2, &interner2, opts());
    pp2.set_include_resolver(Box::new(MemoryResolver::new()));
    let mut r = Reader::new(&snap_pp);
    pp2.snap_restore(&mut r).unwrap();
    assert_eq!(pp2.snap_restore_record(&mut r).unwrap(), RecordCarry::Restored);
    r.finish().unwrap();
    let mf2 = sm2.add_virtual("t.cpp", main.to_owned()).unwrap();
    pp2.enter_next_main_file(mf2).unwrap();
    let _ = tokens(&sm2, &mut pp2);
    let restored = pp2.record().unwrap();

    for (name, first, last, want) in [
        ("P_OBJ", 0, 2, "ns::val"),
        ("P_CONT", 0, 4, "lib::\\\n  X86::x"),
        ("P_OPS", 0, 2, "lib::FEATURE_"),
        ("P_OPS", 0, 4, "lib::FEATURE_##e"),
        ("P_SPLICE", 0, 2, "ns::val"),
        ("P_TRIGRAPH", 0, 2, "ns::val"),
    ] {
        let d_live = find_def(live, &interner, name);
        let d_rest = find_def(restored, &interner2, name);
        let wl = live.body_tokens(&sm, d_live, first, last).expect("live body_tokens");
        let wr = restored.body_tokens(&sm2, d_rest, first, last).expect("restored body_tokens");
        assert_eq!(&sm.text(wl.file)[wl.lo as usize..wl.hi as usize], want);
        assert_eq!(&sm2.text(wr.file)[wr.lo as usize..wr.hi as usize], want);
        assert_eq!((wr.lo, wr.hi), (wl.lo, wl.hi));
        assert_eq!(wr.place, Place::Body { def: d_rest, toks: (first, last) });
        assert_eq!(decoded(restored).body_tokens(&sm2, d_rest, first, last), Some(wr));
    }

    // Virtual prefix (no disk file) has no current source after snapshot restore -> `None`.
    assert_virtual_snapshot_prefix_refused(&opts);
}

fn assert_virtual_snapshot_prefix_refused(opts: &impl Fn() -> PpOptions) {
    let vi = Interner::new();
    let vsm = SourceManager::new();
    let veng = DiagEngine::new(&vsm, &DiagOptions::default(), MemorySink::new());
    let mut vpp = Preprocessor::new(&vsm, &veng, &vi, opts());
    vpp.set_include_resolver(Box::new(MemoryResolver::new()));
    vpp.enter_main_file(
        vsm.add_virtual("virt_prefix.h", "#define V_OBJ a::b\n".to_owned()).unwrap(),
    );
    let _ = tokens(&vsm, &mut vpp);
    vpp.end_main_file().unwrap();
    let mut vwe = Writer::new();
    veng.snap_put(&mut vwe).unwrap();
    let mut vw = Writer::new();
    vpp.snap_put(&mut vw).unwrap();
    vpp.snap_put_record(&mut vw);
    let (vsnap_e, vsnap_pp) = (vwe.into_bytes(), vw.into_bytes());
    let vi2: Interner = from_bytes(&to_bytes(&vi)).unwrap();
    let vsm2: SourceManager = from_bytes(&to_bytes(&vsm)).unwrap();
    let mut veng2 = DiagEngine::new(&vsm2, &DiagOptions::default(), MemorySink::new());
    veng2.snap_restore(&mut Reader::new(&vsnap_e)).unwrap();
    let mut vpp2 = Preprocessor::new(&vsm2, &veng2, &vi2, opts());
    vpp2.set_include_resolver(Box::new(MemoryResolver::new()));
    let mut vr = Reader::new(&vsnap_pp);
    vpp2.snap_restore(&mut vr).unwrap();
    assert_eq!(vpp2.snap_restore_record(&mut vr).unwrap(), RecordCarry::Restored);
    vr.finish().unwrap();
    let vmf = vsm2.add_virtual("vt.cpp", "int x = V_OBJ;\n".to_owned()).unwrap();
    vpp2.enter_next_main_file(vmf).unwrap();
    let _ = tokens(&vsm2, &mut vpp2);
    let vrec = vpp2.record().unwrap();
    let vd = find_def(vrec, &vi2, "V_OBJ");
    assert_eq!(vrec.body_tokens(&vsm2, vd, 0, 2), None);
}

/// Where [`splice_case`] writes the splice and the name after it.
#[derive(Clone, Copy, Debug)]
enum At {
    File,
    Argument,
    Body,
}

/// `text` in the program for `at`: as itself, as an argument, or as the end
/// of a replacement list.
fn splice_program(at: At, text: &str) -> String {
    match at {
        At::File => format!("int v = 1 + {text};\n"),
        At::Argument => format!("#define ID(x) x\nint v = 1 + ID({text});\n"),
        At::Body => format!("#define M 1 + {text}\nint v = M;\n"),
    }
}

/// The spellings of the tokens of `src`.
fn spellings(src: &str, trigraphs: bool) -> Vec<String> {
    let cfg = |o: &mut PpOptions| o.trigraphs = trigraphs;
    with_opts(src, cfg, |r| r.toks.iter().map(|t| t.1.clone()).collect())
}

/// Writes `before` and `written` in each place and asks for the range of
/// the `count` tokens that `written` is, the first spelled `first`. The
/// range starts at the first byte of `written` and holds just that; the
/// token's own location is at `before`. Replacing the range by another name
/// changes those tokens and no other, and `before` is still there (W1).
fn splice_case(before: &str, written: &str, first: &str, count: usize, trigraphs: bool) {
    for at in [At::File, At::Argument, At::Body] {
        let case = format!("{at:?} {before:?} {written:?}");
        let src = splice_program(at, &format!("{before}{written}"));
        let lo = src.find(&format!("{before}{written}")).unwrap() + before.len();
        let hi = lo + written.len();
        let index = with_opts(
            &src,
            |o| o.trigraphs = trigraphs,
            |r| {
                let (index, span) = r.span(first, 0, count);
                let spelled = r.sm.spelling_loc(span.lo);
                let (file, start) = r.sm.offset_of(spelled).unwrap();
                assert_eq!(start as usize, lo - before.len(), "{case}: `Token::span`");
                let w = r.query(span).unwrap_or_else(|e| panic!("{case}: {e:?}"));
                assert_eq!((w.lo as usize, (w.hi - w.lo) as usize), (lo, written.len()), "{case}");
                assert_eq!(&r.sm.text(w.file)[w.lo as usize..w.hi as usize], written, "{case}");
                match (at, w.place) {
                    (At::File, Place::File) | (At::Argument, Place::Arg { arg: 0, .. }) => {}
                    (At::Body, Place::Body { def, toks: (a, b) }) => {
                        assert_eq!((a, b), (2, 1 + u32::try_from(count).unwrap()), "{case}");
                        assert_eq!(r.rec.body_tokens(r.sm, def, a, b), Some(w), "{case}");
                    }
                    (_, place) => panic!("{case}: {place:?}"),
                }
                if count == 1 && !matches!(at, At::File) {
                    let hi = r.sm.loc(file, u32::try_from(hi).unwrap());
                    let token = Span::new(spelled, hi);
                    let macro_token = r.rec.written_macro_token(r.sm, token);
                    assert_eq!(macro_token, Ok(Some(w)), "{case}");
                }
                index
            },
        );
        let mut expected = spellings(&src, trigraphs);
        expected.splice(index..index + count, ["another_name".to_owned()]);
        let edited = format!("{}another_name{}", &src[..lo], &src[hi..]);
        assert!(edited[..lo].ends_with(before), "{case}");
        assert_eq!(spellings(&edited, trigraphs), expected, "{case}");
    }
}

/// [lex.phases]/2: one line splice directly before the token.
#[test]
fn a_range_after_a_splice_starts_at_the_name() {
    splice_case("\\\n", "alpha", "alpha", 1, false);
}

#[test]
fn a_range_after_two_splices_starts_at_the_name() {
    splice_case("\\\n\\\n", "alpha", "alpha", 1, false);
}

#[test]
fn a_range_after_a_cr_lf_splice_starts_at_the_name() {
    splice_case("\\\r\n", "alpha", "alpha", 1, false);
}

#[test]
fn a_range_after_a_splice_with_a_blank_starts_at_the_name() {
    splice_case("\\ \n", "alpha", "alpha", 1, false);
    splice_case("\\ \t\n", "alpha", "alpha", 1, false);
}

#[test]
fn a_range_after_a_splice_starts_at_a_leading_colon_colon() {
    splice_case("\\\n", "::", "::", 1, false);
    splice_case("\\\n", "::alpha", "::", 2, false);
}

/// [lex.trigraph]: `??/` before a newline is a splice where the unit has
/// trigraphs.
#[test]
fn a_range_after_a_trigraph_splice_starts_at_the_name() {
    splice_case("??/\n", "alpha", "alpha", 1, true);
    splice_case("\\\n??/ \r\n", "alpha", "alpha", 1, true);
    // One between two tokens of the range is in it, in a body too.
    splice_case("??/\n", "alpha::??/\nbeta", "alpha", 3, true);
}

/// Without trigraphs the same bytes are the tokens `?`, `?` and `/`, and no
/// range steps over them.
#[test]
fn without_trigraphs_no_range_steps_over_question_marks() {
    for at in [At::File, At::Argument] {
        let src = splice_program(at, "??/\nalpha");
        let lo = u32::try_from(src.find("??/").unwrap()).unwrap();
        with_record(&src, |r| {
            let text = |first, count| {
                let w = r.query(r.span(first, 0, count).1).unwrap();
                (w.lo, &r.sm.text(w.file)[w.lo as usize..w.hi as usize])
            };
            assert_eq!(text("?", 1), (lo, "?"), "{at:?}");
            assert_eq!(text("?", 4), (lo, "??/\nalpha"), "{at:?}");
            assert_eq!(text("alpha", 1), (lo + 4, "alpha"), "{at:?}");
        });
    }
}

/// A splice inside the first token stays in the range, with and without
/// another one before it.
#[test]
fn a_splice_inside_the_first_token_is_in_the_range() {
    splice_case("", "al\\\npha", "alpha", 1, false);
    splice_case("\\\n", "al\\\npha", "alpha", 1, false);
}

/// A splice between two tokens of a range is in it; the range of the token
/// after that splice starts behind it.
#[test]
fn a_splice_between_two_tokens_is_in_the_range() {
    splice_case("", "alpha\\\n::", "alpha", 2, false);
    splice_case("\\\n", "alpha::\\\nbeta", "alpha", 3, false);
    let src = "int v = alpha::\\\nbeta;\n";
    with_record(src, |r| assert_eq!(r.written("beta", 0, 1), "file `beta`"));
}

/// A range that takes in a whole invocation starts at the macro's name.
#[test]
fn a_range_with_an_invocation_starts_after_the_splice() {
    let src = "#define ONE 1\n#define ID(x) x\nint v = \\\nONE + 4, w = ID(\\\nONE + 5);\n";
    with_record(src, |r| {
        assert_eq!(r.written("1", 0, 3), "file `ONE + 4`");
        assert_eq!(r.written("1", 1, 3), "arg 0 of ID#1 `ONE + 5`");
    });
}
