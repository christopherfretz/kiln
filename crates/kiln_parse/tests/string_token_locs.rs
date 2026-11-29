//! Concatenated string literal token locations (clang's
//! `StringLiteral::getNumConcatenated` / `getStrTokenLoc`; spec/ast.md §5.3,
//! WP-3716).

use std::sync::Arc;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{ExprKind, StringKind};
use kiln_ast::ids::{DeclId, ExprId};
use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
use kiln_lex::LexOptions;
use kiln_parse::{ConstexprLimits, ExprExtents, ParseOptions, parse_tu};
use kiln_sema::target::{Arch, Target};
use kiln_source::symbol::Interner;
use kiln_source::{Loc, SourceManager};

struct Parsed {
    sm: SourceManager,
    interner: Arc<Interner>,
    ast: Ast,
}

fn parse(src: &str) -> Parsed {
    let sm = SourceManager::new();
    let file = sm.add_virtual("t.cpp", src.to_owned()).expect("location space");
    let interner = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let engine = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let opts = ParseOptions::default();
    let target = Target::for_arch(Arch::X86_64);
    let tu = parse_tu(&sm, &interner, file, &engine, target, &opts, ConstexprLimits::default());
    assert_eq!(engine.error_count(), 0, "unexpected parse errors: {:?}", sink.diagnostics());
    drop(engine);
    Parsed { sm, interner, ast: tu.ast }
}

/// 1-based `(line, col)` of `loc` (panics if `loc` is a macro loc or invalid).
fn file_lc(sm: &SourceManager, loc: Loc) -> (u32, u32) {
    assert!(!sm.is_macro_loc(loc), "expected file location, got macro loc {loc:?}");
    let lc = sm.line_col(loc).expect("valid file location");
    (lc.line, lc.col)
}

/// Decoded UTF-8 bytes of `StringLiteral` `e` (ordinary / utf-8 / unevaluated).
fn string_text(ast: &Ast, e: ExprId) -> String {
    let (_, bytes) = ast.strings.get(ast.exprs.string_lit(e));
    String::from_utf8_lossy(bytes).into_owned()
}

/// Finds the unique `StringLiteral` whose decoded text equals `want` (for
/// 8-bit encodings).
fn find_string_by_text(ast: &Ast, want: &str) -> ExprId {
    let found: Vec<ExprId> = (1..=ast.exprs.len())
        .map(|i| ExprId::new(i as u32))
        .filter(|&e| {
            ast.exprs.get(e).kind() == ExprKind::StringLiteral && string_text(ast, e) == want
        })
        .collect();
    assert_eq!(found.len(), 1, "expected one StringLiteral with text {want:?}, found {found:?}");
    found[0]
}

/// Finds the unique `Var` declaration named `name` and strips implicit casts
/// from its initializer.
fn var_init_expr(ast: &Ast, name: &str) -> ExprId {
    let d = ast
        .decls
        .ids()
        .find(|&d| {
            ast.decls.get(d).kind() == DeclKind::Var
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .unwrap_or_else(|| panic!("missing variable {name}"));
    let mut e = ast.decls.var(d).unwrap().init.unwrap_or_else(|| panic!("missing init on {name}"));
    while ast.exprs.get(e).kind() == ExprKind::ImplicitCastExpr {
        e = ast.exprs.first_child(e, &ast.lists).expect("cast operand");
    }
    e
}

/// Finds all `DeclId`s of `kind` named `name`.
fn find_decls(ast: &Ast, kind: DeclKind, name: &str) -> Vec<DeclId> {
    ast.decls
        .ids()
        .filter(|&d| {
            ast.decls.get(d).kind() == kind
                && ast
                    .decls
                    .get(d)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .collect()
}

#[test]
fn single_token_string_literal() {
    let p = parse(
        "const char *s = \"a\";\n\
         int n = 42;\n",
    );
    let e = var_init_expr(&p.ast, "s");
    assert_eq!(p.ast.exprs.get(e).kind(), ExprKind::StringLiteral);
    // Single-token literals store nothing in the cold table.
    assert!(p.ast.exprs.cold.string_token_locs.is_empty());
    assert_eq!(p.ast.string_token_count(e), 1);
    assert_eq!(p.ast.exprs.string_token_count(e, &p.ast.lists), 1);
    let locs: Vec<Loc> = p.ast.string_token_locs(e).collect();
    assert_eq!(locs, vec![p.ast.exprs.get(e).loc()]);
    assert_eq!(p.ast.string_token_loc(e, 0), Some(p.ast.exprs.get(e).loc()));
    assert_eq!(p.ast.string_token_loc(e, 1), None);
    assert_eq!(file_lc(&p.sm, locs[0]), (1, 17));

    // Non-StringLiteral expressions return 0 tokens and an empty iterator.
    let n = var_init_expr(&p.ast, "n");
    assert_eq!(p.ast.string_token_count(n), 0);
    assert_eq!(p.ast.string_token_locs(n).collect::<Vec<_>>(), Vec::<Loc>::new());
    assert_eq!(p.ast.string_token_loc(n, 0), None);
}

#[test]
fn three_tokens_on_one_line() {
    let p = parse("const char *s = \"a\" \"b\" \"c\";\n");
    let e = var_init_expr(&p.ast, "s");
    assert_eq!(string_text(&p.ast, e), "abc");
    assert_eq!(p.ast.string_token_count(e), 3);
    let locs: Vec<Loc> = p.ast.string_token_locs(e).collect();
    assert_eq!(locs.len(), 3);
    let coords: Vec<(u32, u32)> = locs.iter().map(|&l| file_lc(&p.sm, l)).collect();
    assert_eq!(coords, vec![(1, 17), (1, 21), (1, 25)]);
    assert_eq!(p.ast.string_token_loc(e, 0), Some(locs[0]));
    assert_eq!(p.ast.string_token_loc(e, 1), Some(locs[1]));
    assert_eq!(p.ast.string_token_loc(e, 2), Some(locs[2]));
    assert_eq!(p.ast.string_token_loc(e, 3), None);
    assert_eq!(p.ast.exprs.end_loc(e), Some(locs[2]));

    // Written extent spans first to last token unchanged.
    let ext =
        ExprExtents::new(&p.ast, &p.sm, &p.interner, LexOptions::new(ParseOptions::default().std));
    let (f, b, end) = ext.written_range(e).expect("string extent");
    assert_eq!(&p.sm.text(f)[b as usize..end as usize], "\"a\" \"b\" \"c\"");
}

#[test]
fn tokens_across_lines() {
    let p = parse(
        "const char *s =\n\
         \"line1\"\n\
         \x20\x20\"line2\"\n\
         \x20\x20\x20\x20\"line3\";\n",
    );
    let e = var_init_expr(&p.ast, "s");
    assert_eq!(string_text(&p.ast, e), "line1line2line3");
    assert_eq!(p.ast.string_token_count(e), 3);
    let lcs: Vec<(u32, u32)> = p.ast.string_token_locs(e).map(|l| file_lc(&p.sm, l)).collect();
    assert_eq!(lcs, vec![(2, 1), (3, 3), (4, 5)]);
}

#[test]
fn macro_piece_in_the_middle() {
    let p = parse(
        "#define M \"m\"\n\
         #define INNER \"in\"\n\
         #define OUTER INNER \"out\"\n\
         #define STR(x) #x\n\
         const char *s1 = \"a\" M \"b\";\n\
         const char *s2 = \"p\" OUTER \"q\";\n\
         const char *s3 = \"x\" STR(hi) \"y\";\n",
    );

    // "a" M "b"
    let e1 = var_init_expr(&p.ast, "s1");
    assert_eq!(string_text(&p.ast, e1), "amb");
    assert_eq!(p.ast.string_token_count(e1), 3);
    let l1: Vec<Loc> = p.ast.string_token_locs(e1).collect();
    assert_eq!(file_lc(&p.sm, l1[0]), (5, 18));
    assert!(p.sm.is_macro_loc(l1[1]), "middle piece M must keep its macro location");
    assert_eq!(file_lc(&p.sm, p.sm.spelling_loc(l1[1])), (1, 11));
    assert_eq!(file_lc(&p.sm, p.sm.expansion_loc(l1[1])), (5, 22));
    assert_eq!(file_lc(&p.sm, l1[2]), (5, 24));

    // "p" OUTER "q" -> 4 tokens: "p", "in" (from INNER via OUTER), "out" (from OUTER), "q"
    let e2 = var_init_expr(&p.ast, "s2");
    assert_eq!(string_text(&p.ast, e2), "pinoutq");
    assert_eq!(p.ast.string_token_count(e2), 4);
    let l2: Vec<Loc> = p.ast.string_token_locs(e2).collect();
    assert_eq!(file_lc(&p.sm, l2[0]), (6, 18));
    assert!(p.sm.is_macro_loc(l2[1]));
    assert_eq!(file_lc(&p.sm, p.sm.spelling_loc(l2[1])), (2, 15));
    assert_eq!(file_lc(&p.sm, p.sm.expansion_loc(l2[1])), (6, 22));
    assert!(p.sm.is_macro_loc(l2[2]));
    assert_eq!(file_lc(&p.sm, p.sm.spelling_loc(l2[2])), (3, 21));
    assert_eq!(file_lc(&p.sm, p.sm.expansion_loc(l2[2])), (6, 22));
    assert_eq!(file_lc(&p.sm, l2[3]), (6, 28));

    // "x" STR(hi) "y" -> 3 tokens; middle piece is a stringized macro loc
    let e3 = var_init_expr(&p.ast, "s3");
    assert_eq!(string_text(&p.ast, e3), "xhiy");
    assert_eq!(p.ast.string_token_count(e3), 3);
    let l3: Vec<Loc> = p.ast.string_token_locs(e3).collect();
    assert_eq!(file_lc(&p.sm, l3[0]), (7, 18));
    assert!(p.sm.is_macro_loc(l3[1]));
    assert_eq!(file_lc(&p.sm, p.sm.expansion_loc(l3[1])), (7, 22));
    assert_eq!(file_lc(&p.sm, l3[2]), (7, 30));
}

#[test]
fn mixed_encodings() {
    let p = parse(
        "const char8_t *s8 = u8\"a\" \"b\";\n\
         const wchar_t *sw = \"a\" L\"b\" \"c\";\n\
         const char16_t *s16 = u\"x\" \"y\";\n\
         const char32_t *s32 = \"x\" U\"y\";\n",
    );
    let e8 = var_init_expr(&p.ast, "s8");
    assert_eq!(p.ast.exprs.string_kind(e8), StringKind::Utf8);
    assert_eq!(p.ast.string_token_count(e8), 2);
    assert_eq!(
        p.ast.string_token_locs(e8).map(|l| file_lc(&p.sm, l)).collect::<Vec<_>>(),
        vec![(1, 21), (1, 27)]
    );

    let ew = var_init_expr(&p.ast, "sw");
    assert_eq!(p.ast.exprs.string_kind(ew), StringKind::Wide);
    assert_eq!(p.ast.string_token_count(ew), 3);
    assert_eq!(
        p.ast.string_token_locs(ew).map(|l| file_lc(&p.sm, l)).collect::<Vec<_>>(),
        vec![(2, 21), (2, 25), (2, 30)]
    );

    let e16 = var_init_expr(&p.ast, "s16");
    assert_eq!(p.ast.exprs.string_kind(e16), StringKind::Utf16);
    assert_eq!(p.ast.string_token_count(e16), 2);
    assert_eq!(
        p.ast.string_token_locs(e16).map(|l| file_lc(&p.sm, l)).collect::<Vec<_>>(),
        vec![(3, 23), (3, 28)]
    );

    let e32 = var_init_expr(&p.ast, "s32");
    assert_eq!(p.ast.exprs.string_kind(e32), StringKind::Utf32);
    assert_eq!(p.ast.string_token_count(e32), 2);
    assert_eq!(
        p.ast.string_token_locs(e32).map(|l| file_lc(&p.sm, l)).collect::<Vec<_>>(),
        vec![(4, 23), (4, 27)]
    );
}

#[test]
fn string_udl() {
    let p = parse(
        "int operator\"\"_s(const char *, unsigned long);\n\
         struct Fixed {\n\
           char data[5];\n\
           constexpr Fixed(const char (&s)[5]) : data{s[0], s[1], s[2], s[3], s[4]} {}\n\
         };\n\
         template <Fixed F> int operator\"\"_f();\n\
         int u1 = \"a\" \"b\"_s;\n\
         int u2 = \"c\"_s \"d\";\n\
         int u3 = \"n1\" \"n2\"_f;\n",
    );
    // Standard (ptr, len) UDL: CallExpr whose arg 0 (through decay) is the StringLiteral.
    for (var, want, expected_lcs) in
        [("u1", "ab", vec![(7, 10), (7, 14)]), ("u2", "cd", vec![(8, 10), (8, 16)])]
    {
        let call = var_init_expr(&p.ast, var);
        assert_eq!(p.ast.exprs.get(call).kind(), ExprKind::CallExpr);
        let mut arg0 = p.ast.lists.at::<ExprId>(p.ast.exprs.call_args(call), 0).expect("arg 0");
        while p.ast.exprs.get(arg0).kind() == ExprKind::ImplicitCastExpr {
            arg0 = p.ast.exprs.first_child(arg0, &p.ast.lists).expect("cast operand");
        }
        assert_eq!(p.ast.exprs.get(arg0).kind(), ExprKind::StringLiteral);
        assert_eq!(string_text(&p.ast, arg0), want);
        assert_eq!(p.ast.string_token_count(arg0), 2);
        assert_eq!(
            p.ast.string_token_locs(arg0).map(|l| file_lc(&p.sm, l)).collect::<Vec<_>>(),
            expected_lcs
        );
    }

    // Class-NTTP string UDL: the rebuilt plain StringLiteral keeps its two token locs.
    let e3 = find_string_by_text(&p.ast, "n1n2");
    assert_eq!(p.ast.string_token_count(e3), 2);
    assert_eq!(
        p.ast.string_token_locs(e3).map(|l| file_lc(&p.sm, l)).collect::<Vec<_>>(),
        vec![(9, 10), (9, 15)]
    );
}

#[test]
fn unevaluated_strings() {
    let p = parse(
        "static_assert(true, \"sa1\" \"sa2\");\n\
         void del() = delete(\"del1\" \"del2\");\n\
         [[deprecated(\"dep1\" \"dep2\")]] void dep();\n\
         extern \"C\" \"\" void ext();\n\
         template <class T> void disc() {\n\
           if constexpr (sizeof(T) == 0) {\n\
             static_assert(false, \"dis1\" \"dis2\");\n\
           }\n\
         }\n\
         void run() { disc<int>(); }\n",
    );

    // static_assert(true, "sa1" "sa2")
    let sa = find_string_by_text(&p.ast, "sa1sa2");
    assert_eq!(p.ast.exprs.string_kind(sa), StringKind::Unevaluated);
    assert_eq!(p.ast.string_token_count(sa), 2);
    assert_eq!(
        p.ast.string_token_locs(sa).map(|l| file_lc(&p.sm, l)).collect::<Vec<_>>(),
        vec![(1, 21), (1, 27)]
    );

    // void del() = delete("del1" "del2")
    let del_decl = find_decls(&p.ast, DeclKind::Function, "del")[0];
    let del_msg = p.ast.decls.cold.delete_message.get(del_decl).copied().expect("delete message");
    assert_eq!(p.ast.exprs.string_kind(del_msg), StringKind::Unevaluated);
    assert_eq!(string_text(&p.ast, del_msg), "del1del2");
    assert_eq!(p.ast.string_token_count(del_msg), 2);
    assert_eq!(
        p.ast.string_token_locs(del_msg).map(|l| file_lc(&p.sm, l)).collect::<Vec<_>>(),
        vec![(2, 21), (2, 28)]
    );

    // [[deprecated("dep1" "dep2")]]: parser builds an unevaluated StringLiteral expr
    let dep = find_string_by_text(&p.ast, "dep1dep2");
    assert_eq!(p.ast.exprs.string_kind(dep), StringKind::Unevaluated);
    assert_eq!(p.ast.string_token_count(dep), 2);
    assert_eq!(
        p.ast.string_token_locs(dep).map(|l| file_lc(&p.sm, l)).collect::<Vec<_>>(),
        vec![(3, 14), (3, 21)]
    );

    // extern "C" "" builds no StringLiteral expression (matching clang's LinkageSpecDecl).
    let ext_strings: Vec<ExprId> = (1..=p.ast.exprs.len())
        .map(|i| ExprId::new(i as u32))
        .filter(|&e| {
            p.ast.exprs.get(e).kind() == ExprKind::StringLiteral && string_text(&p.ast, e) == "C"
        })
        .collect();
    assert!(ext_strings.is_empty());

    // static_assert(false, "dis1" "dis2") in a discarded if-constexpr branch
    let dis = find_string_by_text(&p.ast, "dis1dis2");
    assert_eq!(p.ast.exprs.string_kind(dis), StringKind::Unevaluated);
    assert_eq!(p.ast.string_token_count(dis), 2);
    assert_eq!(
        p.ast.string_token_locs(dis).map(|l| file_lc(&p.sm, l)).collect::<Vec<_>>(),
        vec![(7, 22), (7, 29)]
    );
}

#[test]
fn template_instantiation_keeps_written_token_locs() {
    let p = parse(
        "template <class T>\n\
         const char *tf() { return \"t1\" \"t2\" \"t3\"; }\n\
         const char *a = tf<int>();\n\
         const char *b = tf<double>();\n",
    );
    let fns = find_decls(&p.ast, DeclKind::Function, "tf");
    // Pattern + two specializations.
    assert!(fns.len() >= 3, "expected pattern + 2 specializations, got {}", fns.len());
    let mut checked = 0usize;
    for f in fns {
        let Some(body) = p.ast.decls.function(f).unwrap().body else { continue };
        let stmts: Vec<_> = p.ast.lists.iter(p.ast.stmts.compound_body(body)).collect();
        let ret = stmts[0];
        let mut e = p.ast.stmts.return_value(ret).expect("return expr");
        while p.ast.exprs.get(e).kind() == ExprKind::ImplicitCastExpr {
            e = p.ast.exprs.first_child(e, &p.ast.lists).expect("cast operand");
        }
        assert_eq!(p.ast.exprs.get(e).kind(), ExprKind::StringLiteral);
        assert_eq!(string_text(&p.ast, e), "t1t2t3");
        assert_eq!(p.ast.string_token_count(e), 3);
        assert_eq!(
            p.ast.string_token_locs(e).map(|l| file_lc(&p.sm, l)).collect::<Vec<_>>(),
            vec![(2, 27), (2, 32), (2, 37)]
        );
        checked += 1;
    }
    assert_eq!(checked, 3);
}

#[test]
fn predefined_expr_and_func() {
    let p = parse(
        "const char *plain() { return __func__; }\n\
         template <class T> const char *in_templ() { return __PRETTY_FUNCTION__; }\n\
         const char *inst = in_templ<int>();\n",
    );
    let predefined: Vec<ExprId> = (1..=p.ast.exprs.len())
        .map(|i| ExprId::new(i as u32))
        .filter(|&e| p.ast.exprs.get(e).kind() == ExprKind::PredefinedExpr)
        .collect();
    // plain() + in_templ pattern + in_templ<int>() specialization.
    assert_eq!(predefined.len(), 3);

    let mut non_dep = 0usize;
    let mut dep = 0usize;
    for pe in predefined {
        // PredefinedExpr itself is not a StringLiteral: count 0, empty locs.
        assert_eq!(p.ast.string_token_count(pe), 0);
        assert_eq!(p.ast.string_token_locs(pe).count(), 0);
        match p.ast.exprs.predefined_name(pe) {
            Some(sl) => {
                // Non-dependent PredefinedExpr owns a single-token StringLiteral at its loc,
                // matching clang's `PredefinedExpr::getFunctionName()->getNumConcatenated() == 1`.
                assert_eq!(p.ast.exprs.get(sl).kind(), ExprKind::StringLiteral);
                assert_eq!(p.ast.string_token_count(sl), 1);
                let locs: Vec<Loc> = p.ast.string_token_locs(sl).collect();
                assert_eq!(locs, vec![p.ast.exprs.get(pe).loc()]);
                non_dep += 1;
            }
            None => dep += 1,
        }
    }
    assert_eq!((non_dep, dep), (2, 1));
}

#[test]
fn snapshot_round_trip_keeps_token_locs() {
    let p = parse(
        "#define MID \"mid\"\n\
         const char *one = \"solo\";\n\
         const char *three = \"p1\" \"p2\" \"p3\";\n\
         const char *with_macro = \"a\" MID \"b\";\n\
         static_assert(true, \"sa1\" \"sa2\");\n",
    );

    let bytes = kiln_snap::to_bytes(&(p.sm, p.ast));
    let (sm2, ast2): (SourceManager, Ast) =
        kiln_snap::from_bytes(&bytes).expect("restore (SourceManager, Ast)");

    let e_solo = find_string_by_text(&ast2, "solo");
    assert_eq!(ast2.string_token_count(e_solo), 1);
    assert!(ast2.exprs.cold.string_token_locs.get(e_solo).is_none());
    assert_eq!(file_lc(&sm2, ast2.string_token_loc(e_solo, 0).unwrap()), (2, 19));

    let e_three = find_string_by_text(&ast2, "p1p2p3");
    assert_eq!(ast2.string_token_count(e_three), 3);
    assert_eq!(
        ast2.string_token_locs(e_three).map(|l| file_lc(&sm2, l)).collect::<Vec<_>>(),
        vec![(3, 21), (3, 26), (3, 31)]
    );

    let e_macro = find_string_by_text(&ast2, "amidb");
    assert_eq!(ast2.string_token_count(e_macro), 3);
    let l_macro: Vec<Loc> = ast2.string_token_locs(e_macro).collect();
    assert_eq!(file_lc(&sm2, l_macro[0]), (4, 26));
    assert!(sm2.is_macro_loc(l_macro[1]));
    assert_eq!(file_lc(&sm2, sm2.spelling_loc(l_macro[1])), (1, 13));
    assert_eq!(file_lc(&sm2, sm2.expansion_loc(l_macro[1])), (4, 30));
    assert_eq!(file_lc(&sm2, l_macro[2]), (4, 34));

    let e_sa = find_string_by_text(&ast2, "sa1sa2");
    assert_eq!(ast2.string_token_count(e_sa), 2);
    assert_eq!(
        ast2.string_token_locs(e_sa).map(|l| file_lc(&sm2, l)).collect::<Vec<_>>(),
        vec![(5, 21), (5, 27)]
    );
}
