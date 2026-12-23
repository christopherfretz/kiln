# THROWAWAY: applied to a SEPARATE worktree only. In fold_var_init, for a final / NotConstant automatic variable, ask what the
# pre-WP-5606 prepass would have answered at the end of the unit (constant init, then the fallback) and print a line when it folds.
p='crates/kiln_codegen/src/fold.rs'
s=open(p).read()
a="    if b.ast.is_init_final(var) {\n        return (None, false);\n    }\n"
assert s.count(a)==1
s=s.replace(a,'''    if std::env::var_os("KILN_WP5606").is_some() && is_local(b.ast, var) && !is_static_local(b.ast, var) {
        use kiln_ast::decl::VarEvalState as V;
        let st = b.ast.decls.var(var).map(|v| v.eval.state());
        let fin = b.ast.is_init_final(var);
        if st == Some(V::NotConstant) {
            let c = oven.fold_constant_init(b, e, var).filter(|&v| kiln_oven::automatic_referent(b.ast, v).is_none());
            let f = c.is_none() && is_scalar(b.ast, var) && {
                oven.set_fold_addr_int(true);
                let v = oven.fold_rvalue(b, e);
                oven.set_fold_addr_int(false);
                v.is_some()
            };
            eprintln!("WP5606 {} final={fin} end-constant={} end-folds={f} {var:?} {:?}",
                if c.is_some() || (fin && f) { "MOVED" } else { "SAME" }, c.is_some(), b.ast.decls.get(var).name());
        } else {
            eprintln!("WP5606 STATE {}", match st { Some(V::Value(_)) => "constant", Some(V::NotEvaluated) => "not-evaluated", _ => "other" });
        }
    }
'''+a); open(p,'w').write(s)
