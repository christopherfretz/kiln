import re
src=open('$B/wp-5606-probes/steps.py').read()
# reuse exactly the late_definition_locals.rs substitutions of steps.py
i=src.index("L='crates/kiln_driver/tests/late_definition_locals.rs'"); j=src.index("s=open(T+L).read(); a=")
h=src[src.index('def ed('):src.index("A='const STATIC")]
T='$B/worktrees/wp-5606/'; exec(h+src[i:j])
p=T+'spec/ast.md'; s=open(p).read()
a='''images carry the verdict in `VarData.eval` as before; there is no new
field and no format change.
'''
assert s.count(a)==1
s=s.replace(a,a+'''
**Limit.** A declaration image (`-fkiln-bmi-image`) does not carry an
instantiation made in the module. The importer instantiates the function
template itself, with the module's later definitions visible, so a variable
in it (automatic or `static`) can be `Constant` where the module's own
instantiation is `NotConstant`: 30 for 55 in
`an_importer_answers_as_the_text`. Clang imports the module's
instantiation, and so does an importer that replays the module's source.
'''); open(p,'w').write(s)
