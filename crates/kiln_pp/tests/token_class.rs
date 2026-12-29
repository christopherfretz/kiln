//! The class that the builtin-macro literal table gives each token the
//! preprocessor makes, as delivered (spec/pp.md "Builtin-macro literal
//! table", WP-6897). What a client reads of the literals among them is
//! tested in `kiln_parse`; here also tokens that are no literal.
#![forbid(unsafe_code)]

mod common;

use common::PREDEFINES;
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::{Interner, Std, TokKind};
use kiln_pp::{BuiltinToken, CoordinateBuiltinKind, PpOptions, Preprocessor, Shape, TokenClass};
use kiln_source::SourceManager;

/// The tokens of `text` with their classes, and how many errors it has.
fn classes(text: &str) -> (Vec<(String, Option<TokenClass>)>, usize) {
    let src = format!(
        "#define S2(x) #x\n#define S(x) S2(x)\n#define C2(a, b) a##b\n\
         #define C(a, b) C2(a, b)\n#define ID(x) x\n#line 7 \"f\"\n{text}\n"
    );
    let interner = Interner::new();
    let sm = SourceManager::new();
    let main = sm.add_virtual("t.cpp", src).unwrap();
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let mut opts = PpOptions::new(Std::Cxx20);
    PREDEFINES.clone_into(&mut opts.predefines);
    opts.builtin_literals = true;
    let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
    pp.enter_main_file(main);
    let mut out = Vec::new();
    loop {
        let t = pp.next();
        if t.kind == TokKind::Eof {
            break;
        }
        let class = pp.builtin_token_of(t.span.lo).map(BuiltinToken::class);
        out.push((kiln_lex::spelling(&sm, &t, pp.lex_options()).into_owned(), class));
    }
    drop(pp);
    drop(engine);
    (out, sink.diagnostics().len())
}

#[test]
fn every_made_token_has_its_class() {
    use TokenClass::{Core, Text};
    let line = |shape| Some(TokenClass::Place(CoordinateBuiltinKind::Line, shape));
    let file = |shape| Some(TokenClass::Place(CoordinateBuiltinKind::File, shape));
    for (text, spelling, class) in [
        ("__LINE__", "7", line(Shape::Raw)),
        ("ID(ID(__LINE__))", "7", line(Shape::Raw)),
        ("C(__LINE__, )", "7", line(Shape::Raw)),
        ("S(__LINE__)", "\"7\"", line(Shape::Str)),
        ("C(L, __FILE__)", "L\"f\"", file(Shape::PrefixRaw)),
        ("C(u8, S(__LINE__))", "u8\"7\"", line(Shape::PrefixStr)),
        ("C(L, S2(a))", "L\"a\"", Some(Text)),
        ("S(S(__LINE__))", "\"\\\"7\\\"\"", Some(Text)),
        // An identifier is no literal with a prefix.
        ("C(L, __LINE__)", "L7", Some(Core)),
        ("C(u8, __COUNTER__)", "u80", Some(Core)),
        ("S(C(L, __LINE__))", "\"L7\"", Some(Text)),
        // Nor is a literal with a suffix, or another prefix.
        ("C(__FILE__, _s)", "\"f\"_s", Some(Core)),
        ("C(L, C(__FILE__, _s))", "L\"f\"_s", Some(Core)),
        ("C(R, S2(a))", "R\"a\"", Some(Core)),
        ("C(1, __LINE__)", "17", Some(Core)),
        ("C(a, b)", "ab", None),
        ("C(L, \"a\")", "L\"a\"", None),
        ("a", "a", None),
    ] {
        let (got, _) = classes(text);
        assert_eq!(got, [(spelling.to_owned(), class)], "{text}");
    }
}

/// The tokens of an invalid paste are delivered on their own: the left one as
/// what the paste made, the right one as it was.
#[test]
fn an_invalid_paste_makes_no_place() {
    let line = Some(TokenClass::Place(CoordinateBuiltinKind::Line, Shape::Raw));
    let core = Some(TokenClass::Core);
    for (text, want) in [
        ("C(+, __LINE__)", [("+", core), ("7", line)]),
        ("C(__LINE__, +)", [("7", core), ("+", None)]),
    ] {
        let (got, errors) = classes(text);
        assert_eq!(errors, 1, "{text}");
        assert_eq!(got, want.map(|(t, c)| (t.to_owned(), c)), "{text}");
    }
}
