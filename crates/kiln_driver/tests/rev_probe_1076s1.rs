// Review probes for PR #1076 stage 1. Part 1: append to crates/kiln_driver/tests/exact_path_oracle.rs
// (uses its helpers). Part 2: crates/kiln_driver/examples/rev1076.rs (P cost + map-run tool;
// env REV_NOFLOOR=1 drops the paste floor, REV_NS=<id> describes a P' namespace).

// Review probes (PR #1076 stage 1). Appended to a copy of exact_path_oracle.rs
// so the oracle helpers are in scope. Each probe prints its map; none asserts
// beyond the P/P' error counts so all outcomes are visible.
// ===========================================================================

fn rev_describe(ast: &Ast, d: DeclId) -> String {
    let k = ast.decls.get(d).kind();
    format!("{:?} {:?} '{}'", d, k, decl_ident(ast, d))
}

fn rev_run(
    label: &str,
    files: &[(&str, &str)],
    build_edit: impl Fn(&Ast, &SourceManager, &Path) -> ExactPathEdit + Send + Sync,
    watch: &[(DeclKind, &str)],
) {
    let dir = Scratch::new(label);
    let mut main = PathBuf::new();
    for (i, (rel, text)) in files.iter().enumerate() {
        let p = dir.write(rel, text);
        if i == 0 {
            main = p;
        }
    }
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let watch: Vec<(DeclKind, String)> = watch.iter().map(|(k, n)| (*k, (*n).to_owned())).collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let edit = build_edit(p_ast, p_sm, &main);
        let moves_set: BTreeSet<DeclId> = edit.moves.iter().map(|m| m.decl).collect();
        let out = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
            let (n_ast, n_sm) = (u.front_end.ast, u.front_end.sm);
            let inv = u.decl_map.verify_invariants(p_ast, n_ast);
            let findings = check_decl_map_oracle(p_ast, n_ast, n_sm, u.decl_map, &moves_set);
            eprintln!("[{label}] verify_invariants={inv:?} oracle_findings={}", findings.len());
            for f in &findings {
                eprintln!("[{label}]   ORACLE {f}");
            }
            for (k, n) in &watch {
                for d in named(p_ast, *k, n) {
                    let img = u.decl_map.get(d);
                    let img_s = img.map(|x| {
                        let own = n_ast.decls.get(x).ctx().map(|c| decl_ident(n_ast, c).to_owned());
                        format!("{} (ctx {:?})", rev_describe(n_ast, x), own)
                    });
                    let own_p = p_ast.decls.get(d).ctx().map(|c| decl_ident(p_ast, c).to_owned());
                    eprintln!(
                        "[{label}]   {} (ctx {:?}) -> {:?} reason={:?}",
                        rev_describe(p_ast, d),
                        own_p,
                        img_s,
                        u.decl_map.unmapped_reason(d)
                    );
                }
            }
        });
        match out {
            Ok(o) => eprintln!("[{label}] P' errors={} first={:?}", o.report.errors, o.report.first_error),
            Err(e) => eprintln!("[{label}] run_exact_path ERR: {e}"),
        }
    })
    .unwrap();
    eprintln!("[{label}] P errors={} first={:?}", r.errors, r.first_error);
}

fn rev_find_in_ns(ast: &Ast, k: DeclKind, name: &str, ns: &str) -> DeclId {
    let opens = find_ns_openings(ast, ns);
    named(ast, k, name)
        .into_iter()
        .find(|&d| opens.contains(&ast.enclosing_namespace(d)))
        .unwrap_or_else(|| panic!("no {k:?} {name} in {ns}"))
}

#[test]
fn rev_tier3_semantic_changes_on_kept_decls() {
    // N::T moves to M; kept decls in N mention T only in tier-3 positions.
    let code = concat!(
        "struct T { char c[1]; };\n",
        "namespace N {\n",
        "struct T { char c[2]; };\n",
        "void defarg(int x = sizeof(T));\n",
        "int initv = sizeof(T);\n",
        "void body() { T t; (void)t; }\n",
        "struct S { int m = sizeof(T); S() : k(sizeof(T)) {} int k; };\n",
        "enum E { e0 = sizeof(T) };\n",
        "template<class U = T> struct D {};\n",
        "void usesD(D<>);\n",
        "constexpr int ce = sizeof(T);\n",
        "}\n",
        "namespace M {\n",
        "}\n",
    );
    rev_run(
        "tier3-kept",
        &[("t.cpp", code)],
        |p_ast, p_sm, main| {
            let t = rev_find_in_ns(p_ast, DeclKind::CXXRecord, "T", "N");
            let m = find_ns_openings(p_ast, "M");
            build_move_edit(p_ast, p_sm, main, t, paste_offset_for_dst(p_ast, p_sm, &m, true))
        },
        &[
            (DeclKind::Function, "defarg"),
            (DeclKind::Var, "initv"),
            (DeclKind::Function, "body"),
            (DeclKind::CXXRecord, "S"),
            (DeclKind::Field, "m"),
            (DeclKind::CXXConstructor, "S"),
            (DeclKind::EnumConstant, "e0"),
            (DeclKind::ClassTemplate, "D"),
            (DeclKind::Function, "usesD"),
            (DeclKind::Var, "ce"),
            (DeclKind::Var, "t"),
        ],
    );
}

#[test]
fn rev_nttp_rebind_template_pattern_cascade() {
    let code = concat!(
        "struct T {};\n",
        "namespace N {\n",
        "struct T {};\n",
        "template<T* p> struct X { int mem; void f(); };\n",
        "template<class U, T* p = nullptr> void g(U);\n",
        "}\n",
        "namespace M {\n",
        "}\n",
    );
    rev_run(
        "nttp-cascade",
        &[("t.cpp", code)],
        |p_ast, p_sm, main| {
            let t = rev_find_in_ns(p_ast, DeclKind::CXXRecord, "T", "N");
            let m = find_ns_openings(p_ast, "M");
            build_move_edit(p_ast, p_sm, main, t, paste_offset_for_dst(p_ast, p_sm, &m, true))
        },
        &[
            (DeclKind::ClassTemplate, "X"),
            (DeclKind::CXXRecord, "X"),
            (DeclKind::Field, "mem"),
            (DeclKind::CXXMethod, "f"),
            (DeclKind::FunctionTemplate, "g"),
            (DeclKind::Function, "g"),
            (DeclKind::NonTypeTemplateParm, "p"),
        ],
    );
}

#[test]
fn rev_dependent_call_found_set_grows() {
    let code = concat!(
        "namespace N {\n",
        "int f(int);\n",
        "template<class T> auto g(T t) -> decltype(f(t));\n",
        "template<class T> void h(T t) requires requires { f(t); };\n",
        "}\n",
        "namespace S {\n",
        "long f(long);\n",
        "}\n",
    );
    rev_run(
        "dep-found-set",
        &[("t.cpp", code)],
        |p_ast, p_sm, main| {
            let f = rev_find_in_ns(p_ast, DeclKind::Function, "f", "S");
            let n = find_ns_openings(p_ast, "N");
            build_move_edit(p_ast, p_sm, main, f, paste_offset_for_dst(p_ast, p_sm, &n, true))
        },
        &[
            (DeclKind::Function, "f"),
            (DeclKind::FunctionTemplate, "g"),
            (DeclKind::FunctionTemplate, "h"),
        ],
    );
}

#[test]
fn rev_explicit_spec_rebinds_primary() {
    let code = concat!(
        "namespace N {\n",
        "template<class T> void g(T);\n",
        "template<class T> void g(T*);\n",
        "template<> void g(int*);\n",
        "}\n",
        "namespace M {\n",
        "}\n",
    );
    rev_run(
        "explicit-spec-primary",
        &[("t.cpp", code)],
        |p_ast, p_sm, main| {
            // move the second primary g(T*)
            let gs = named(p_ast, DeclKind::FunctionTemplate, "g");
            let m = find_ns_openings(p_ast, "M");
            build_move_edit(p_ast, p_sm, main, gs[1], paste_offset_for_dst(p_ast, p_sm, &m, true))
        },
        &[(DeclKind::FunctionTemplate, "g"), (DeclKind::Function, "g")],
    );
}

#[test]
fn rev_inline_ns_reopen() {
    let code = concat!(
        "namespace X {\n",
        "inline namespace V {\n",
        "namespace N { void a(); }\n",
        "}\n",
        "namespace N { void b(); }\n",
        "}\n",
        "namespace Dst {\n",
        "}\n",
    );
    rev_run(
        "inline-ns-reopen",
        &[("t.cpp", code)],
        |p_ast, p_sm, main| {
            let n0 = find_ns_openings(p_ast, "N")[0];
            let d = find_ns_openings(p_ast, "Dst");
            build_move_edit(p_ast, p_sm, main, n0, paste_offset_for_dst(p_ast, p_sm, &d, true))
        },
        &[(DeclKind::Namespace, "N"), (DeclKind::Function, "a"), (DeclKind::Function, "b")],
    );
}

#[test]
fn rev_swap_defs_with_kept_fwd_decls() {
    let code = concat!(
        "namespace A {\n",
        "struct T;\n",
        "struct T { int a; };\n",
        "}\n",
        "namespace B {\n",
        "struct T;\n",
        "struct T { int a; };\n",
        "}\n",
        "void f(A::T*);\n",
    );
    rev_run(
        "swap-defs",
        &[("t.cpp", code)],
        |p_ast, p_sm, main| {
            let ts = named(p_ast, DeclKind::CXXRecord, "T");
            // ts: [A fwd, A def, B fwd, B def] (+ injected names maybe)
            let defs: Vec<DeclId> = ts
                .iter()
                .copied()
                .filter(|&d| {
                    let fr = p_ast.decl_extents.decl_file_range(d, p_sm).ok();
                    fr.is_some_and(|fr| fr.end - fr.start > 12)
                })
                .collect();
            let (a_def, b_def) = (defs[0], defs[1]);
            let fa = p_ast.decl_extents.decl_file_range(a_def, p_sm).unwrap();
            let fb = p_ast.decl_extents.decl_file_range(b_def, p_sm).unwrap();
            // Same length texts: swap in place.
            let ta = fa.text(p_sm).unwrap().to_owned();
            let tb = fb.text(p_sm).unwrap().to_owned();
            ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: main.to_path_buf(),
                    replacements: vec![
                        TextReplacement::new(fa.start, fa.end, tb.clone()),
                        TextReplacement::new(fb.start, fb.end, ta.clone()),
                    ],
                }],
                moves: vec![
                    MovedDecl { decl: a_def, target_file: main.to_path_buf(), target_start: fb.start, target_end: fb.end },
                    MovedDecl { decl: b_def, target_file: main.to_path_buf(), target_start: fa.start, target_end: fa.end },
                ],
                paste_floor: None,
            }
        },
        &[(DeclKind::CXXRecord, "T"), (DeclKind::Field, "a"), (DeclKind::Function, "f")],
    );
}

#[test]
fn rev_friend_and_block_extern_redecl() {
    let code = concat!(
        "namespace N {\n",
        "void g(int);\n",
        "struct S { friend void g(int); };\n",
        "void user() { extern void h(int); }\n",
        "void h(int);\n",
        "}\n",
        "namespace M {\n",
        "}\n",
    );
    rev_run(
        "friend-redecl",
        &[("t.cpp", code)],
        |p_ast, p_sm, main| {
            let g = named(p_ast, DeclKind::Function, "g")[0];
            let m = find_ns_openings(p_ast, "M");
            build_move_edit(p_ast, p_sm, main, g, paste_offset_for_dst(p_ast, p_sm, &m, true))
        },
        &[(DeclKind::Function, "g"), (DeclKind::Friend, ""), (DeclKind::Function, "h")],
    );
}

#[test]
fn rev_conversion_and_base_change() {
    let code = concat!(
        "struct T {};\n",
        "struct B { virtual void v(); };\n",
        "namespace N {\n",
        "struct T {};\n",
        "struct B {};\n",
        "struct C { operator T(); };\n",
        "struct D : B { void v(); };\n",
        "}\n",
        "namespace M {\n",
        "}\n",
    );
    rev_run(
        "conv-base",
        &[("t.cpp", code)],
        |p_ast, p_sm, main| {
            let t = rev_find_in_ns(p_ast, DeclKind::CXXRecord, "T", "N");
            let b = rev_find_in_ns(p_ast, DeclKind::CXXRecord, "B", "N");
            let m = find_ns_openings(p_ast, "M");
            build_multi_move_edit(p_ast, p_sm, main, &[t, b], paste_offset_for_dst(p_ast, p_sm, &m, true))
        },
        &[(DeclKind::CXXConversion, ""), (DeclKind::CXXRecord, "D"), (DeclKind::CXXMethod, "v")],
    );
}

#[test]
fn rev_floor_header_dropped() {
    let hdr = "int floor_decl;\n";
    let code = "#include \"h.h\"\nnamespace N {\nstruct T {};\n}\nnamespace M {\n}\n";
    rev_run(
        "floor-dropped",
        &[("t.cpp", code), ("h.h", hdr)],
        |p_ast, p_sm, main| {
            let t = rev_find_in_ns(p_ast, DeclKind::CXXRecord, "T", "N");
            let floor = named(p_ast, DeclKind::Var, "floor_decl")[0];
            let m = find_ns_openings(p_ast, "M");
            let mut e = build_move_edit(p_ast, p_sm, main, t, paste_offset_for_dst(p_ast, p_sm, &m, true));
            // Also drop the include line (bytes 0..15) and re-add it at EOF.
            let inc_len = u32_of("#include \"h.h\"\n".len());
            e.file_edits[0].replacements.insert(0, TextReplacement::delete(0, inc_len));
            e.moves[0].target_start -= inc_len;
            e.moves[0].target_end -= inc_len;
            let eof = u32_of(code.len());
            e.file_edits[0].replacements.push(TextReplacement::insert(eof, "#include \"h.h\"\n"));
            e.paste_floor = Some(floor);
            e
        },
        &[(DeclKind::Var, "floor_decl"), (DeclKind::CXXRecord, "T")],
    );
    rev_run(
        "floor-dropped-entirely",
        &[("t.cpp", code), ("h.h", hdr)],
        |p_ast, p_sm, main| {
            let t = rev_find_in_ns(p_ast, DeclKind::CXXRecord, "T", "N");
            let floor = named(p_ast, DeclKind::Var, "floor_decl")[0];
            let m = find_ns_openings(p_ast, "M");
            let mut e = build_move_edit(p_ast, p_sm, main, t, paste_offset_for_dst(p_ast, p_sm, &m, true));
            let inc_len = u32_of("#include \"h.h\"\n".len());
            e.file_edits[0].replacements.insert(0, TextReplacement::delete(0, inc_len));
            e.moves[0].target_start -= inc_len;
            e.moves[0].target_end -= inc_len;
            e.paste_floor = Some(floor);
            e
        },
        &[(DeclKind::Var, "floor_decl"), (DeclKind::CXXRecord, "T")],
    );
}

fn rev_hooks_compare(label: &str, code: &str, pick: impl Fn(&Ast) -> (Vec<DeclId>, &'static str) + Send + Sync, watch: &[(DeclKind, &str)]) {
    let dir = Scratch::new(label);
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    let watch: Vec<(DeclKind, String)> = watch.iter().map(|(k, n)| (*k, (*n).to_owned())).collect();
    let r = run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let (decls, dst) = pick(p_ast);
        let opens = find_ns_openings(p_ast, dst);
        let paste_at = paste_offset_for_dst(p_ast, p_sm, &opens, true);
        let edit = build_multi_move_edit(p_ast, p_sm, &main, &decls, paste_at);
        let file_ident = kiln_ast::exact_map::file_identity_of_path(&main);
        let orig_bytes = std::fs::read(&main).unwrap();
        let (edited_bytes, sorted_reps) = kiln_ast::exact_map::validate_and_apply_replacements(
            &orig_bytes,
            &edit.file_edits[0].replacements,
        )
        .unwrap();
        let resolved_edits = vec![kiln_ast::exact_map::ResolvedFileEdit {
            file: file_ident.clone(),
            replacements: sorted_reps,
        }];
        let resolved_moves: Vec<kiln_ast::exact_map::ResolvedMove> = edit
            .moves
            .iter()
            .map(|m| kiln_ast::exact_map::ResolvedMove {
                decl: m.decl,
                target_file: file_ident.clone(),
                target_start: m.target_start,
                target_end: m.target_end,
            })
            .collect();
        let mut ov = kiln_source::Overlay::new();
        ov.write(&main, Arc::from(edited_bytes)).unwrap();
        let mut o2 = opts_with_extents();
        o2.overlay = Some(Arc::new(ov));
        let rr = run_front_end("kiln++", &cl, o2, |fe_prime| {
            let (n_ast, n_sm) = (fe_prime.ast, fe_prime.sm);
            let mut canon = Vec::new();
            for (rev, perm) in [(false, false), (true, false), (false, true), (true, true)] {
                let hooks = kiln_ast::exact_map::BuildTestHooks { reverse_sweep: rev, permute_proposers: perm };
                let (m, stats) = DeclMap::build_with_hooks_and_stats(
                    p_ast, p_sm, n_ast, n_sm, &resolved_edits, &resolved_moves, hooks,
                );
                eprintln!("[{label}] hooks rev={rev} perm={perm} stats={stats:?} inv={:?}", m.verify_invariants(p_ast, n_ast));
                for (k, n) in &watch {
                    for d in named(p_ast, *k, n) {
                        eprintln!("[{label}]    {} -> {:?} {:?}", rev_describe(p_ast, d), m.get(d), m.unmapped_reason(d));
                    }
                }
                canon.push(m.to_canonical_string());
            }
            eprintln!("[{label}] all-identical={}", canon.iter().all(|c| c == &canon[0]));
        })
        .unwrap();
        eprintln!("[{label}] P' errors={} {:?}", rr.errors, rr.first_error);
    })
    .unwrap();
    eprintln!("[{label}] P errors={} {:?}", r.errors, r.first_error);
}

#[test]
fn rev_order_dependence_transient_split() {
    // r1 = f(::T), r2 = f(T) are one entity in P (T = ::T there). Src::T moves
    // into N in front of both, so r2 becomes a new f(N::T) entity in P' and
    // fails its own I-sig. While r2 is still in R the entity is split; `h`
    // references f through a template argument.
    let code = concat!(
        "struct T {};\n",
        "namespace N {\n",
        "void f(::T);\n",
        "void f(T);\n",
        "}\n",
        "template<void (*)(::T)> struct H {};\n",
        "H<&N::f> h;\n",
        "namespace Src {\n",
        "struct T {};\n",
        "}\n",
    );
    rev_hooks_compare(
        "order-split",
        code,
        |p_ast| (vec![rev_find_in_ns(p_ast, DeclKind::CXXRecord, "T", "Src")], "N"),
        &[(DeclKind::Function, "f"), (DeclKind::Var, "h")],
    );
}

#[test]
fn rev_implicit_member_derived_props() {
    // N::T has a throwing copy ctor and N::U a deleted one; ::T / ::U are
    // trivial. Moving N::T and N::U out rebinds S::m / S::u, so S's implicit
    // copy constructor changes noexcept-ness (and deletedness) while its
    // parameter type `const S&` still corresponds.
    let code = concat!(
        "struct T {};\n",
        "struct U {};\n",
        "namespace N {\n",
        "struct T { T(); T(const T&) noexcept(false); };\n",
        "struct U { U(); U(const U&) = delete; };\n",
        "struct S { T m; };\n",
        "struct V { U u; };\n",
        "struct W { T m; W(const W&) = default; W(); };\n",
        "inline void use(S& s, W& w) { S s2(s); W w2(w); (void)s2; (void)w2; }\n",
        "inline void usev(V* v) { (void)v; }\n",
        "}\n",
        "namespace M {\n",
        "}\n",
    );
    rev_run(
        "implicit-derived",
        &[("t.cpp", code)],
        |p_ast, p_sm, main| {
            let t = rev_find_in_ns(p_ast, DeclKind::CXXRecord, "T", "N");
            let u = rev_find_in_ns(p_ast, DeclKind::CXXRecord, "U", "N");
            let m = find_ns_openings(p_ast, "M");
            build_multi_move_edit(p_ast, p_sm, main, &[t, u], paste_offset_for_dst(p_ast, p_sm, &m, true))
        },
        &[(DeclKind::CXXRecord, "S"), (DeclKind::CXXRecord, "W"), (DeclKind::CXXRecord, "V"), (DeclKind::Field, "m")],
    );
}

#[test]
fn rev_implicit_member_derived_props_detail() {
    // Same as above, but print every constructor of S/W/V with exception spec.
    let code = concat!(
        "struct T {};\n",
        "namespace N {\n",
        "struct T { T(); T(const T&) noexcept(false); };\n",
        "struct S { T m; };\n",
        "struct W { T m; W(const W&) = default; W(); };\n",
        "inline void use(S& s, W& w) { S s2(s); W w2(w); (void)s2; (void)w2; }\n",
        "}\n",
        "namespace M {\n",
        "}\n",
    );
    let dir = Scratch::new("impl-detail");
    let main = dir.write("t.cpp", code);
    let cl: Vec<String> = ["-fsyntax-only", "-std=c++20", main.to_str().unwrap()].iter().map(|s| (*s).to_owned()).collect();
    run_front_end("kiln++", &cl, opts_with_extents(), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let t = rev_find_in_ns(p_ast, DeclKind::CXXRecord, "T", "N");
        let m = find_ns_openings(p_ast, "M");
        let edit = build_move_edit(p_ast, p_sm, &main, t, paste_offset_for_dst(p_ast, p_sm, &m, true));
        run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts_with_extents(), &edit, |u| {
            let n_ast = u.front_end.ast;
            for d in p_ast.decls.ids() {
                if p_ast.decls.get(d).kind() != DeclKind::CXXConstructor {
                    continue;
                }
                let owner = p_ast.decls.get(d).ctx().map(|c| decl_ident(p_ast, c).to_owned());
                let fty = |ast: &Ast, x: DeclId| -> String {
                    let ty = ast.decls.get(x).ty().unwrap();
                    let c = ast.types.canonical(ty);
                    match ast.types.view(c.ty()) {
                        kiln_ast::types::TypeView::Function(f) => format!("{:?}", ast.types.exc_spec(&f)),
                        _ => "?".into(),
                    }
                };
                let img = u.decl_map.get(d);
                eprintln!(
                    "[impl-detail] ctor {d:?} of {owner:?} implicit={} exc_P={} -> {img:?} exc_P'={:?} reason={:?}",
                    p_ast.decls.get(d).has(kiln_ast::decl::DeclFlags::IMPLICIT),
                    fty(p_ast, d),
                    img.map(|x| fty(n_ast, x)),
                    u.decl_map.unmapped_reason(d)
                );
            }
        })
        .unwrap();
    })
    .unwrap();
}

/// Over-refusal: an EXISTING header namespace that certification leaves unmapped
/// (here MacroExpansion) has no pre-image in P', so the P' floor check reports it as a
/// "new namespace opening" before the floor. Any floored edit on a TU that includes
/// libstdc++ (`_GLIBCXX_BEGIN_NAMESPACE_CXX11`) is refused the same way.
#[test]
fn rev_floor_unmapped_header_ns_is_not_new() {
    let hdr = "#define BEGIN_NS namespace macro_ns {\n#define END_NS }\nBEGIN_NS\nint hx;\nEND_NS\n";
    let code = "#include \"h.h\"\nint floor_decl;\nnamespace N {\nstruct T {};\n}\nnamespace M {\n}\n";
    rev_run(
        "floor-unmapped-header-ns",
        &[("t.cpp", code), ("h.h", hdr)],
        |p_ast, p_sm, main| {
            let t = rev_find_in_ns(p_ast, DeclKind::CXXRecord, "T", "N");
            let floor = named(p_ast, DeclKind::Var, "floor_decl")[0];
            let m = find_ns_openings(p_ast, "M");
            let mut e = build_move_edit(p_ast, p_sm, main, t, paste_offset_for_dst(p_ast, p_sm, &m, true));
            e.paste_floor = Some(floor);
            e
        },
        &[(DeclKind::Var, "floor_decl"), (DeclKind::CXXRecord, "T"), (DeclKind::Var, "hx")],
    );
}

// ===================== examples/rev1076.rs =====================
//! Review measurement harness for PR #1076 stage 1 (not committed).
//! usage: rev1076 p <0|1> -- <kiln++ args>
//!        rev1076 map <k> <samples> -- <kiln++ args>   (main file = last arg)
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use kiln_ast::Ast;
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::DeclId;
use kiln_driver::exact_path::{
    DeclMap, ExactPathConfig, ExactPathEdit, ExactPathError, FileEdit, MovedDecl, TextReplacement,
    UnmappedReason, run_exact_path,
};
use kiln_driver::front_end::{FrontEndOptions, run_front_end};
use kiln_source::SourceManager;

fn status_kib(key: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|t| {
            t.lines().find_map(|l| l.strip_prefix(key).map(|r| r.split_whitespace().next().unwrap_or("0").parse().unwrap_or(0)))
        })
        .unwrap_or(0)
}

fn opts(log: bool) -> FrontEndOptions {
    let mut o = FrontEndOptions::default();
    o.decl_extents = true;
    o.record_lookups = log;
    o
}

fn loc_str(ast: &Ast, sm: &SourceManager, d: DeclId) -> String {
    match sm.line_col(ast.decls.get(d).loc()) {
        Some(lc) => {
            let f = sm.file_name(lc.file);
            let f = f.rsplit('/').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/");
            format!("{f}:{}", lc.line)
        }
        None => "<noloc>".into(),
    }
}

fn snippet(ast: &Ast, sm: &SourceManager, d: DeclId) -> String {
    ast.decl_extents
        .decl_file_range(d, sm)
        .ok()
        .and_then(|fr| fr.text(sm).map(|t| t.chars().take(110).collect::<String>().replace('\n', " ")))
        .unwrap_or_else(|| "<no text>".into())
}

fn owner_of(ast: &Ast, d: DeclId) -> Option<DeclId> {
    ast.described_template(d).or_else(|| ast.decls.get(d).ctx())
}

fn main() {
    let mut a = std::env::args().skip(1);
    let mode = a.next().unwrap();
    let p1 = a.next().unwrap();
    let p2 = if mode == "map" { a.next().unwrap() } else { String::new() };
    assert_eq!(a.next().as_deref(), Some("--"));
    let cl: Vec<String> = a.collect();
    if mode == "p" {
        let log = p1 == "1";
        let t0 = Instant::now();
        let r = run_front_end("kiln++", &cl, opts(log), |fe| {
            (fe.ast.decls.len(), fe.lookups.map_or(0, |l| l.lookups.len()))
        })
        .unwrap();
        let ms = t0.elapsed().as_secs_f64() * 1e3;
        let (n, entries) = r.value.unwrap();
        println!(
            "P log={log} wall_ms={ms:.1} hwm_mib={:.1} decls={n} log_entries={entries} errors={}",
            status_kib("VmHWM:") as f64 / 1024.0,
            r.errors
        );
        return;
    }
    let k: usize = p1.parse().unwrap();
    let samples: usize = p2.parse().unwrap();
    let main = PathBuf::from(cl.last().unwrap());
    let r = run_front_end("kiln++", &cl, opts(true), |fe| {
        let (p_ast, p_sm) = (fe.ast, fe.sm);
        let cfg = ExactPathConfig::from_front_end(fe);
        let main_fid = fe.main_file.unwrap();
        let in_main = |d: DeclId| {
            p_ast.decl_extents.decl_file_range(d, p_sm).is_ok_and(|fr| fr.file == main_fid)
        };
        let mut cands: Vec<(DeclId, u32, u32)> = Vec::new();
        for d in p_ast.decls.ids() {
            let n = p_ast.decls.get(d);
            if n.kind() != DeclKind::Function || !in_main(d) {
                continue;
            }
            let Some(c) = n.ctx() else { continue };
            let ns_or_tu = |x: DeclId| x == p_ast.tu || p_ast.decls.get(x).kind() == DeclKind::Namespace;
            if !ns_or_tu(c) {
                continue;
            }
            if p_ast.decls.lexical_ctx(d).is_some_and(|l| !ns_or_tu(l)) {
                continue;
            }
            if p_ast.redecls_of(p_ast.first(d)).count() != 1 {
                continue;
            }
            let Ok(fr) = p_ast.decl_extents.decl_file_range(d, p_sm) else { continue };
            cands.push((d, fr.start, fr.end));
        }
        let floor = p_ast
            .decls
            .ids()
            .filter(|&d| {
                in_main(d)
                    && p_ast.decls.lexical_ctx(d).is_some_and(|l| l == p_ast.tu)
                    && !p_ast.decls.get(d).name().is_empty()
            })
            .min_by_key(|&d| p_ast.decl_extents.decl_file_range(d, p_sm).map(|fr| fr.start).unwrap_or(u32::MAX));
        println!("P decls={} candidates={} floor={floor:?}", p_ast.decls.len(), cands.len());
        let step = (cands.len() / k.max(1)).max(1);
        let orig = std::fs::read_to_string(&main).unwrap();
        let mut refusals: BTreeMap<String, usize> = BTreeMap::new();
        let mut first_map: Option<DeclMap> = None;
        for (i, &(d, s, e)) in cands.iter().step_by(step).take(k).enumerate() {
            let text = &orig[s as usize..e as usize];
            let pre = format!("inline namespace rev_mv{i} {{\n");
            let ins = format!("{pre}{text}\n}}");
            let ts = s + pre.len() as u32;
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit { path: main.clone(), replacements: vec![TextReplacement::new(s, e, ins)] }],
                moves: vec![MovedDecl { decl: d, target_file: main.clone(), target_start: ts, target_end: ts + (e - s) }],
                paste_floor: if std::env::var_os("REV_NOFLOOR").is_some() { None } else { floor }.filter(|&f| p_ast.decl_extents.decl_file_range(f, p_sm).is_ok_and(|fr| fr.end <= s)),
            };
            let t0 = Instant::now();
            let out = run_exact_path(p_ast, p_sm, &cfg, "kiln++", &cl, opts(false), &edit, |u| {
                if let Some(ns) = std::env::var("REV_NS").ok().and_then(|v| v.parse::<u32>().ok()) {
                    let (na, nsm) = (u.front_end.ast, u.front_end.sm);
                    let nd = na.decls.ids().nth(ns as usize).unwrap();
                    let (nl, nt) = (loc_str(na, nsm, nd), snippet(na, nsm, nd));
                    println!("  P' {nd:?} kind={:?} name={:?} at {nl} text={nt:?} pre_image={:?}", na.decls.get(nd).kind(), na.decls.get(nd).name(), u.decl_map.pre_image(nd));
                    for pd in p_ast.decls.ids() {
                        if p_ast.decls.get(pd).kind() == DeclKind::Namespace && loc_str(p_ast, p_sm, pd) == nl {
                            println!("    P twin {pd:?} text={:?} image={:?} unmapped={:?}", snippet(p_ast, p_sm, pd), u.decl_map.get(pd), u.decl_map.unmapped_reason(pd));
                        }
                    }
                    let mut nsu: BTreeMap<String, usize> = BTreeMap::new();
                    for pd in p_ast.decls.ids() {
                        if p_ast.decls.get(pd).kind() == DeclKind::Namespace && !p_ast.decls.get(pd).has(kiln_ast::decl::DeclFlags::IMPLICIT) && u.decl_map.get(pd).is_none() {
                            *nsu.entry(format!("{:?}", u.decl_map.unmapped_reason(pd))).or_default() += 1;
                        }
                    }
                    println!("  explicit P namespaces left unmapped (each a would-be 'new namespace opening'): {nsu:?}");
                }
                (u.front_end.ast.decls.len(), u.decl_map.get(d).is_some())
            });
            let ms = t0.elapsed().as_secs_f64() * 1e3;
            match out {
                Ok(rep) => {
                    let (nn, moved_mapped) = rep.report.value.unwrap_or((0, false));
                    let dm = rep.decl_map.unwrap();
                    let total = dm.total_len();
                    let mapped = dm.mapped_len();
                    let mut hist: BTreeMap<String, usize> = BTreeMap::new();
                    for r in dm.unmapped().values() {
                        *hist.entry(format!("{r:?}")).or_default() += 1;
                    }
                    let syn = hist.get("Synthesized").copied().unwrap_or(0);
                    let own = hist.get("OwnerUnmapped").copied().unwrap_or(0);
                    let mac = hist.get("MacroExpansion").copied().unwrap_or(0);
                    let ns = (total - syn) as f64;
                    println!(
                        "move#{i} {} -> P'errors={} P'decls={nn} moved_mapped={moved_mapped} exact_ms={ms:.0} hwm_mib={:.0} mapped={:.1}% mapped_nonsyn={:.1}% owner_nonsyn={:.1}% macro_nonsyn={:.1}%",
                        loc_str(p_ast, p_sm, d), rep.report.errors,
                        status_kib("VmHWM:") as f64 / 1024.0,
                        100.0 * mapped as f64 / total as f64,
                        100.0 * mapped as f64 / ns,
                        100.0 * own as f64 / ns,
                        100.0 * mac as f64 / ns,
                    );
                    println!("    hist {hist:?}");
                    if first_map.is_none() {
                        first_map = Some(dm);
                    }
                }
                Err(err) => {
                    let kind = match &err {
                        ExactPathError::InvalidMove { .. } => "InvalidMove",
                        ExactPathError::InputDrift { .. } => "InputDrift",
                        ExactPathError::FloorViolation(_) => "FloorViolation",
                        _ => "Other",
                    };
                    *refusals.entry(kind.into()).or_default() += 1;
                    println!("move#{i} {} REFUSED {kind}: {err}", loc_str(p_ast, p_sm, d));
                }
            }
        }
        println!("refusals {refusals:?}");
        if let Some(dm) = first_map {
            // Root-cause histogram for OwnerUnmapped: walk owners until a non-OwnerUnmapped decl.
            let mut roots: BTreeMap<String, usize> = BTreeMap::new();
            let mut root_decls: BTreeMap<DeclId, usize> = BTreeMap::new();
            for (&d, &r) in dm.unmapped() {
                if r != UnmappedReason::OwnerUnmapped {
                    continue;
                }
                let mut cur = d;
                let mut root = "chain-too-long".to_string();
                for _ in 0..64 {
                    let Some(o) = owner_of(p_ast, cur) else { root = "no-owner".into(); break };
                    match dm.unmapped_reason(o) {
                        Some(UnmappedReason::OwnerUnmapped) => cur = o,
                        Some(other) => {
                            root = format!("{other:?}/{:?}", p_ast.decls.get(o).kind());
                            *root_decls.entry(o).or_default() += 1;
                            break;
                        }
                        None => {
                            root = format!("owner-MAPPED/{:?}", p_ast.decls.get(o).kind());
                            *root_decls.entry(o).or_default() += 1;
                            break;
                        }
                    }
                }
                *roots.entry(root).or_default() += 1;
            }
            println!("OwnerUnmapped root causes: {roots:?}");
            let mut top: Vec<(usize, DeclId)> = root_decls.iter().map(|(&d, &n)| (n, d)).collect();
            top.sort_by(|a, b| b.cmp(a));
            for (n, d) in top.iter().take(12) {
                println!(
                    "  root {d:?} {:?} reason={:?} cascades={n} at {} :: {}",
                    p_ast.decls.get(*d).kind(),
                    dm.unmapped_reason(*d),
                    loc_str(p_ast, p_sm, *d),
                    snippet(p_ast, p_sm, *d)
                );
            }
            // Samples.
            for want in [UnmappedReason::OwnerUnmapped, UnmappedReason::ReferentUnmapped, UnmappedReason::SignatureChanged] {
                let all: Vec<DeclId> = dm.unmapped().iter().filter(|&(_, &r)| r == want).map(|(&d, _)| d).collect();
                let st = (all.len() / samples.max(1)).max(1);
                println!("sample {want:?} (n={}):", all.len());
                for &d in all.iter().step_by(st).take(samples) {
                    let o = owner_of(p_ast, d);
                    println!(
                        "  {d:?} {:?} at {} owner={:?}({:?}, {:?}) :: {}",
                        p_ast.decls.get(d).kind(),
                        loc_str(p_ast, p_sm, d),
                        o,
                        o.map(|o| p_ast.decls.get(o).kind()),
                        o.and_then(|o| dm.unmapped_reason(o)),
                        snippet(p_ast, p_sm, d)
                    );
                }
            }
        }
    })
    .unwrap();
    println!("P errors={} first={:?}", r.errors, r.first_error.map(|f| f.message));
}
