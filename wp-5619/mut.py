import re
def sub(p,a,b,n=1):
    s=open(p).read(); assert s.count(a)==n,(p,a[:80],s.count(a)); open(p,'w').write(s.replace(a,b))
def M(n): return f'std::env::var("MUT").is_ok_and(|m| m == "{n}")'
X='crates/kiln_sema/src/expansion.rs'
s=open(X).read()
i=s.index("The tests kept: those of `i == 0`"); j=s.index("if i == 1 {",i)
s=s[:j]+f"if i == 1 && !({M('M64')}) {{"+s[j+len("if i == 1 {"):]
j=s.index("if i == 1 {",j)
s=s[:j]+f"if i == 1 && !({M('M68')}) {{"+s[j+len("if i == 1 {"):]
j=s.index("return Some(counted(i, vec![c0, c]));")
s=s[:j]+f"return Some(counted(i, if {M('M69')} {{ vec![c0] }} else {{ vec![c0, c] }}));"+s[j+len("return Some(counted(i, vec![c0, c]));"):]
k=s.rindex("self.retire_decomposition(v);"); s=s[:k]+f"if !({M('M61')}) {{ self.retire_decomposition(v); }}"+s[k+len("self.retire_decomposition(v);"):]
a="self.kind_of(d) == DeclKind::Var && self.ast.decls.get(d).ctx() == Some(f)"
assert s.count(a)==1; s=s.replace(a,f"self.kind_of(d) == DeclKind::Var && (self.ast.decls.get(d).ctx() == Some(f) || {M('M52')})")
open(X,'w').write(s)
sub('crates/kiln_ast/src/reach.rs',"if self.probes\n                && let Some(&l) = ast.decls.cold.eval_loops.get(d)",f"if self.probes && !({M('M41')})\n                && let Some(&l) = ast.decls.cold.eval_loops.get(d)")
sub('crates/kiln_ast/src/expr_extent.rs',"stack.extend(ast.lists.iter::<ExprId>(x.count));",f"if !({M('M9')}) {{ stack.extend(ast.lists.iter::<ExprId>(x.count)); }}")
N='crates/kiln_ast/src/ns_lookup_default_reach.rs'
sub(N,"if let Some(&l) = ast.decls.cold.eval_loops.get(d) {",f"if let Some(&l) = ast.decls.cold.eval_loops.get(d) && !({M('M39')}) {{")
sub(N,"for e in lists.iter::<ExprId>(x.count) {",f"for e in lists.iter::<ExprId>(x.count).filter(|_| !({M('M40')})) {{")
H='crates/kiln_ast/src/held.rs'
sub(H,"vars.filter(|d| loose.contains(d))",f"vars.filter(|d| loose.contains(d) && !({M('M34')}))")
sub(H,"&& loose.contains(&d)\n            {\n                faults.push(HeldVarFault::Recorded(d));\n            }\n        }\n        for (_, r)",f"&& loose.contains(&d) && !({M('M35')})\n            {{\n                faults.push(HeldVarFault::Recorded(d));\n            }}\n        }}\n        for (_, r)")
sub(H,"if let Some(d) = r.entity\n                && loose.contains(&d)",f"if let Some(d) = r.entity && !({M('M36')})\n                && loose.contains(&d)")
sub(H,"faults.sort_by_key(|f| f.var().raw());",f"if !({M('M31')}) {{ faults.sort_by_key(|f| f.var().raw()); }}")
sub(H,"self.odr_uses.named().filter(|&d| apart(d))",f"self.odr_uses.named().filter(|&d| apart(d) && !({M('ODR')}))")
sub('crates/kiln_driver/src/codegen_cmd.rs',"verify_held_vars: crate::env::verify_held_vars(&a.env),",f"verify_held_vars: crate::env::verify_held_vars(&a.env) && !({M('M89')}),")
sub('crates/kiln_driver/src/syntax_cmd.rs',"verify_held_vars: crate::env::verify_held_vars(&a.env),",f"verify_held_vars: crate::env::verify_held_vars(&a.env) && !({M('M90')}),")
sub('crates/kiln_driver/src/env.rs','env.var_os("KILN_VERIFY_HELD_VARS").is_some_and(|v| v == "1")',f'env.var_os("KILN_VERIFY_HELD_VARS").is_some_and(|v| v == "1" || {M("M91")})')
sub('crates/kiln_sema/src/static_init_facts.rs',"|| self.is_retired_static(d)",f"|| self.is_retired_static(d) && !({M('F1')})")
O='crates/kiln_sema/src/odr_uses.rs'
sub(O,"let keep = !vars.contains(&exprs.decl(r));",f"let keep = !vars.contains(&exprs.decl(r)) || {M('F4pend')};")
sub(O,"        if self.ast.odr_uses.is_on() {\n            for &v in vars {",f"        if self.ast.odr_uses.is_on() && !({M('F4rec')}) {{\n            for &v in vars {{")
sub(O,"self.odr_pattern_vars.retain(|q| !vars.contains(&q.d));",f"self.odr_pattern_vars.retain(|q| !vars.contains(&q.d) || {M('F4pat')});")
