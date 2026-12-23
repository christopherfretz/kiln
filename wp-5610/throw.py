import sys
def sub(p, pairs):
    s=open(p).read()
    for a,b in pairs:
        assert s.count(a)==1,(p,s.count(a),a)
        s=s.replace(a,b)
    open(p,'w').write(s)
R=sys.argv[1]+'/crates/kiln_sema/src/'
sub(R+'overload/oper.rs',[
("        let reversed_too = ops.len() == 2 && self.should_add_reversed(d, ops[1]);\n        if self.kind_of(d)",
 "        let reversed_too = ops.len() == 2 && self.should_add_reversed(d, ops[1]);\n        let n = set.cands.len();\n        if self.kind_of(d)"),
("                if let Some(c) = set.cands.last_mut() {\n                    c.adl_only = adl_only;\n                }\n            } else {",
 "                if let Some(c) = set.cands.get_mut(n) {\n                    c.adl_only = adl_only;\n                }\n            } else {"),
("            if let Some(c) = set.cands.last_mut() {\n                c.rewrite = rewrite;\n                c.adl_only",
 "            if let Some(c) = set.cands.get_mut(n) {\n                c.rewrite = rewrite;\n                c.adl_only"),
("            self.add_reversed(set, d, found, CandidateKind::Function, rw);\n            if let Some(c) = set.cands.last_mut() {",
 "            let n = set.cands.len();\n            self.add_reversed(set, d, found, CandidateKind::Function, rw);\n            if let Some(c) = set.cands.get_mut(n) {"),
("                self.add_candidate(set, d, f, CandidateKind::Method, IcsOptions::NONE);\n                if let Some(x) = set.cands.last_mut() {",
 "                let n = set.cands.len();\n                self.add_candidate(set, d, f, CandidateKind::Method, IcsOptions::NONE);\n                if let Some(x) = set.cands.get_mut(n) {"),
("        set.object = Some(a);\n        set.args[0] = o;\n        if self.kind_of(d)",
 "        set.object = Some(a);\n        set.args[0] = o;\n        let n = set.cands.len();\n        if self.kind_of(d)"),
("        let n = set.cands.len() - 1;\n        let r = set.cands[n]",
 "        if set.cands.len() == n {\n            return;\n        }\n        let r = set.cands[n]"),
])
