#!/usr/bin/env python3
# Applies a throwaway switch KILN_MUT=<name> to the worktree given as argv[1]. Never commit the result.
import sys
W=sys.argv[1]
def ed(p, pairs):
    f=f"{W}/{p}"; s=open(f).read()
    for a,b in pairs:
        assert s.count(a)==1,(p,s.count(a),a); s=s.replace(a,b)
    open(f,'w').write(s)
M='kiln_ast::written_refs::mutant'
f=f"{W}/crates/kiln_ast/src/written_refs.rs"; s=open(f).read()
s+='''
/// Throwaway: the mutant `KILN_MUT` names.
pub fn mutant(n: &str) -> bool {
    static M: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    M.get_or_init(|| std::env::var("KILN_MUT").unwrap_or_default()) == n
}
'''
open(f,'w').write(s)
ed("crates/kiln_sema/src/written_refs/reflect.rs",[
 ("        self.ast.written_refs.set_reflect_operand(id?);","        if %s(\"no-mark\") { return id; }\n        self.ast.written_refs.set_reflect_operand(id?);"%M),
 ("        let ReflectName { at, q } = written?;\n        if !self.records","""        let ReflectName { at, mut q } = written?;
        if %(M)s("drop-qual") { q = RefQualifier::default(); }
        if matches!(target, Target::Decl(..)) && %(M)s("drop-name") { return None; }
        if matches!(target, Target::Dependent(..)) && %(M)s("drop-dependent") { return None; }
        if let Target::Decl(d, _) = target && %(M)s("drop-argument") && self.kind_of(d) == DeclKind::Function
            && self.diags.sm().offset_of(at.written.lo).is_some_and(|(f, o)| self.diags.sm().text(f).get(..o as usize).is_some_and(|t| t.ends_with("<^^"))) { return None; }
        let target = match target {
            Target::Decl(d, f) if %(M)s("alias-target") && self.kind_of(d) == DeclKind::NamespaceAlias =>
                Target::Decl(self.ast.resolve_alias(d), f),
            Target::Decl(d, _) if %(M)s("drop-found") => Target::Decl(d, None),
            Target::Decl(d, _) if %(M)s("ft-specialization") && self.kind_of(d) == DeclKind::FunctionTemplate =>
                Target::Decl(self.templated_or_self(d), Some(d)),
            t => t,
        };
        if !self.records"""%{'M':M}),
 ("            self.written_walk_prov.exprs.remove(&e);\n            return id;","""            self.written_walk_prov.exprs.remove(&e);
            if let Some(id) = id && %s("dependent-complete") {
                let set = self.ast.written_refs.intern_routes(&[], &[], 0);
                self.ast.written_refs.set_routes(id, set);
            }
            return id;"""%M),
 ("        let Some(ReflectName { at, q }) = written else { return };\n        let id = self.note_written_name(","        if %s(\"drop-template-id\") { return; }\n        let Some(ReflectName { at, q }) = written else { return };\n        let id = self.note_written_name("%M),
 ("        if let Target::Dependent(x) = target {\n            return self.note_written_spec","        if %s(\"drop-specialization\") { return false; }\n        if let Target::Dependent(x) = target {\n            return self.note_written_spec"%M),
 ("!= REF_DEPENDENT {\n            return false;","!= REF_DEPENDENT && !%s(\"record-again\") {\n            return false;"%M),
])
ed("crates/kiln_sema/src/reflect_operand.rs",[
 ("        let (r, target, walk) = self.reflect_dn(qual, name, written, name_loc, loc, end);\n","""        let (r, target, mut walk) = self.reflect_dn(qual, name, written, name_loc, loc, end);
        if name.as_ident().is_none() && %(M)s("drop-operator") { return r; }
        if %(M)s("second-lookup") { walk = Some(self.lookup_name_provenance(name, LookupKind::Ordinary).1); }
"""%{'M':M}),
 ("        let class = qual.filter(|q| self.kind_of(q.ctx) == DeclKind::CXXRecord);\n","        let written = written.filter(|_| !%s(\"drop-destructor\"));\n        let class = qual.filter(|q| self.kind_of(q.ctx) == DeclKind::CXXRecord);\n"%M),
])
ed("crates/kiln_driver/src/requal.rs",[
 ("        if refs.is_reflect_operand(id) {\n            check_reflect","        if refs.is_reflect_operand(id) && !%s(\"query-ordinary\") {\n            check_reflect"%M),
])
ed("crates/kiln_driver/src/requal/in_place.rs",[
 ("if !refs.is_reflect_operand(id) ||","if !refs.is_reflect_operand(id) || %s(\"in-place-ordinary\") ||"%M),
])
ed("crates/kiln_sema/src/bmi_image/refs.rs",[
 ("        for &id in &t.reflect_operands {\n            self.ast","        for &id in t.reflect_operands.iter().filter(|_| !%s(\"image-drops-mark\")) {\n            self.ast"%M),
])
ed("crates/kiln_ast/src/written_refs_carry.rs",[
 ("            reflect_operands: s.reflect_operands,","            reflect_operands: if crate::written_refs::mutant(\"pch-drops-mark\") { Vec::new() } else { s.reflect_operands },"),
])

ed("crates/kiln_ast/src/written_refs.rs",[
 ("        let r = SpecRef { flags: r.flags & !SPEC_DEAD, ..r };","        let r = SpecRef { flags: r.flags & !SPEC_DEAD, routes: r.routes.filter(|_| !mutant(\"spec-no-route\")), ..r };"),
])
