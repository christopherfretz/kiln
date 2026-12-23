import sys
W=sys.argv[1]+'/'
def sub(p,a,b,n=1):
    s=open(W+p).read(); assert s.count(a)==n,(p,a,s.count(a)); open(W+p,'w').write(s.replace(a,b))
A='crates/kiln_ast/src/lib.rs'; s=open(W+A).read()
s+='''
/// Whether the environment turns the test mutant `m` on.
pub fn kiln_mut(m: &str) -> bool {
    static M: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    M.get_or_init(|| std::env::var("KILN_MUT").unwrap_or_default()) == m
}
'''
open(W+A,'w').write(s)
MT='kiln_ast::kiln_mut'
L='crates/kiln_sema/src/lambda/mod.rs'; K='crates/kiln_sema/src/written_keys.rs'
sub(L,'if call_template.is_none() {\n                self.note_trailing','if call_template.is_none() && !%s("nongeneric") {\n                self.note_trailing'%MT)
sub(L,'                } else {\n                    self.repeat_constraint_region(tt, &[ct]);','                } else if !%s("conversion") {\n                    self.repeat_constraint_region(tt, &[ct]);'%MT)
sub(K,'if !has(entity)\n                    && has(pattern)','if !%s("pattern")\n                    && !has(entity)\n                    && has(pattern)'%MT)
sub(K,'let of_template = |d| {\n            self.ast.template_parm(d).is_some()\n                || self.ast.described_template(d).is_some()\n                || self.ast.partial_spec_info(d).is_some()\n                || self.kind_of(d) == DeclKind::Concept',
'let m = %s;\n        if m("guard") {\n            return false;\n        }\n        let of_template = |d| {\n            (!m("parm") && self.ast.template_parm(d).is_some())\n                || (!m("described") && self.ast.described_template(d).is_some())\n                || (!m("partial") && self.ast.partial_spec_info(d).is_some())\n                || (!m("concept") && self.kind_of(d) == DeclKind::Concept)'%MT)
sub(K,'|| (self.kind_of(d) == DeclKind::Var\n                    && self.ast.spec_info(d).is_none()','|| (!m("var")\n                    && self.kind_of(d) == DeclKind::Var\n                    && (m("varspec") || self.ast.spec_info(d).is_none())')
sub(K,'            at = outer(d);\n            from = from','            if m("outer") {\n                return false;\n            }\n            at = outer(d);\n            from = from')
sub('crates/kiln_sema/src/class/compare/default.rs','        } else {\n            self.repeat_constraint_region(f, &[s]);','        } else if !%s("equality") {\n            self.repeat_constraint_region(f, &[s]);'%MT)
sub('crates/kiln_sema/src/written_refs/selection_verify.rs','recorded.get(&template).or_else(|| recorded.get(&own))','recorded.get(&template).or_else(|| if %s("verify") { None } else { recorded.get(&own) })'%MT)
