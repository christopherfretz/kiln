p='crates/kiln_driver/src/lib.rs'; s=open(p).read()
s=s.replace("\npub mod syntax_cmd;","\nmod proto_order;\npub mod syntax_cmd;",1); assert "proto_order" in s
open(p,'w').write(s)
p='crates/kiln_driver/src/syntax_cmd.rs'; s=open(p).read()
a='''    let _ = writeln!(head, "sizes {before} -> {}", sizes(tu));
'''
assert a in s
s=s.replace(a,a+'''    if let Ok(p) = std::env::var("KILN_PROTO_ORDER") {
        let t = std::time::Instant::now();
        let v = crate::proto_order::order(&tu.ast, tu.ast.lang_c, 22);
        let _ = writeln!(head, "us order={} vars={}", t.elapsed().as_micros(), v.len());
        let ast = &tu.ast;
        let mut anon = kiln_abi::mangle::AnonIds::default();
        let mut o = String::new();
        for (d, k) in v {
            let f = ast.redecls_of(d).find_map(|r| ast.decls.var(r).and_then(|v| v.spec.static_init_fact()));
            let w = f.map_or("none".to_owned(), |f| format!("{:?}/{:?}", f.init, f.destruction).replace(' ', ""));
            let _ = writeln!(o, "{k} {} {} {w}", ast.first(d).index(), kiln_abi::mangle::mangle_decl(ast, &mut anon, d));
        }
        let _ = std::fs::write(p, o);
        // Specializations and what is known of their first instantiation.
        let (mut cls, mut poi, mut vars, mut fns, mut undecl, mut mem, mut mpoi, mut expl) = (0, 0, 0, 0, 0, 0, 0, 0);
        let mut empty = 0;
        for d in ast.decls.ids() {
            if ast.first(d) != d {
                continue;
            }
            if let Some((_, s)) = ast.spec_info(d) {
                use kiln_ast::templates::SpecKind as S;
                if ast.decls.function(d).is_some() {
                    fns += 1;
                    continue;
                }
                match s.kind {
                    S::Undeclared => undecl += 1,
                    S::ExplicitSpecialization => expl += 1,
                    _ => {
                        if ast.decls.var(d).is_some() {
                            vars += 1;
                        } else {
                            cls += 1;
                            if ast.definition(d).is_none_or(|x| ast.decls.members(x).next().is_none()) {
                                empty += 1;
                            }
                        }
                        if s.point_of_instantiation != Loc::INVALID {
                            poi += 1;
                        }
                    }
                }
            } else if let Some((_, m)) = ast.member_spec_info(d)
                && ast.decls.function(d).is_none()
            {
                mem += 1;
                if m.point_of_instantiation != Loc::INVALID {
                    mpoi += 1;
                }
            }
        }
        let _ = writeln!(head, "specs class={cls} var={vars} with-poi={poi} fn={fns} undeclared={undecl} explicit={expl} class-without-members={empty} member-class-or-var={mem} with-poi={mpoi} completed-records={} end-of-tu={} ref-var={} fn-def-insts={}", ast.decls.completed_records().len(), ast.templates.end_of_tu_defs().len(), ast.templates.ref_var_insts().len(), ast.decls.fn_def_insts().len());
    }
''',1)
open(p,'w').write(s)
