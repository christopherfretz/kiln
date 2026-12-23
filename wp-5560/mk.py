import re
P='$B/wp-5560-probes/'
rc={}
for o in('operands','dep','splice','extra'):
    n=None
    for l in open(P+f'out-{o}.txt'):
        if l.startswith('=== '): n=l[4:].strip()
        m=re.match(r'  (kiln|gcc ) rc=(\d+)',l)
        if m: rc.setdefault(n,[]).append(m[2])
out=open(P+'body.md').read()
for t,o in(('Operands','operands'),('Templates','dep'),('Splices, annotations, consteval blocks','splice'),('Further operands','extra')):
    out+=f'### {t}\n\n```\n'
    for l in open(P+f'spec-{o}.txt'):
        if l.startswith('## '):
            n=l[3:].strip(); out+=f'// ==== {n}: kiln {rc[n][0]}, GCC {rc[n][1]}\n'
        else: out+=l
    out+='```\n\n'
out+='### PCH and module\n\n```\n// ==== header (module form: the same declarations exported from module M)\n'+open(P+'carry/h.h').read()+'// ==== main file\n'+open(P+'carry/m.cpp').read()+'// ==== move, after: rejected by both compilers\n'+open(P+'mv-after.cpp').read()+'```\n'
open(P+'REPORT.md','w').write(out)
