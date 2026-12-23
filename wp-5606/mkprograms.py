B='$B/wp-5606-probes/'
OUT='$B/worktrees/wp-5606/crates/kiln_driver/tests/late_definition_locals/programs.txt'
f=lambda x:'reject' if x.startswith('E:') else x
rows=[l.rstrip('\n').split('\t') for l in open(B+'main.tsv')][1:]
exc={}
bcp='u_bcp m_bcp defer_bcp_inline defer_bcp_lambda defer_bcp_method defer_bcp_static defer_bcp_tmpl corner_friend_inline_bcp'.split()
exc['x_bcp']='30 WP-5620'
exc.update(EXTRA_EXC if 'EXTRA_EXC' in globals() else {})
out=['''# Programs whose block-scope variables are initialized from something
# defined later in the unit (tests/late_definition_locals.rs). A header
# line is `==== <name> <answer>`: the exit code clang 22, clang 19 and
# kiln give, or `reject`; `<-O0>/<-O2>` where it depends on optimization
# (`__builtin_constant_p`). ` kiln <answer> <WP>` after it: what kiln gives
# today, and the package that changes it. 30 is the value with the later
# definition, 55 the one without.
''']
def add(n,src,a):
    e=exc.get(n)
    if n in bcp: assert a=='55'; a='55/30'
    out.append('==== %s %s%s\n%s\n'%(n,a,' kiln '+e if e else '',src.strip()))
for r in rows:
    a=f(r[1]); assert a==f(r[2]),r
    add(r[0],open(B+'p/%s.cpp'%r[0]).read(),a)
more=dict(one='55',order='30',order2='61',ptr='61',static='61')
for n,a in more.items(): add('shared_'+n,open(B+'dup/%s.cpp'%n).read(),a)
for n,a in dict(bcp_inline=55,bcp_lambda=55,bcp_method=55,bcp_static=55,bcp_tmpl=55,ir_inline=55,ir_isce=9,ir_ref_inline=55,ir_tmpl=55).items():
    add('defer_'+n,open(B+'defer/%s.cpp'%n).read(),str(a))
for n,a in dict(corner_now=55,corner_inline=55,corner_shared=66,friend_inline=55,friend_inline_bcp=55,friend_inline_lambda=55,friend_inline_sa55='reject',friend_sa55='reject',friend_vla=55).items():
    add('corner_'+n.removeprefix('corner_'),open(B+'late/p/%s.cpp'%n).read(),str(a))
open(OUT,'w').write('\n'.join(out))
