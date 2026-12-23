#!/usr/bin/env python3
"""census.py <spec file> : spec = blocks separated by lines '## name'; rest = program (using info=... is prepended on line 1).
Prints per program: source, kiln rows per line, kiln rc / errors, gcc rc / errors. Writes census/<name>.cpp"""
import sys,subprocess,os,re,concurrent.futures as cf
K=os.environ.get('K','$B/bin/main-301d44dbb/kiln++'); G='$B/gcc16/usr/local/bin/g++'
out='$B/wp-5560-probes/census'
env=dict(os.environ,LD_LIBRARY_PATH='$B/gcc16/usr/local/lib64')
blocks=[];cur=None
for l in open(sys.argv[1]):
    if l.startswith('## '): cur=[l[3:].strip(),[]];blocks.append(cur)
    elif cur: cur[1].append(l.rstrip('\n'))
def run(b):
    n,body=b
    while body and not body[-1].strip(): body.pop()
    src='\n'.join(['using info = decltype(^^int);']+body)+'\n'
    p=f'{out}/{n}.cpp'; open(p,'w').write(src)
    F=['-std=c++26','-freflection','-fsyntax-only']
    k=subprocess.run([K,*F,'-fkiln-dump-written-refs',n+'.cpp'],capture_output=True,text=True,cwd=out)
    g=subprocess.run([G,*F,n+'.cpp'],capture_output=True,text=True,cwd=out,env=env)
    r=[f'=== {n}']
    rows={}
    for l in k.stdout.splitlines():
        if "'info' ->" in l or 'builtin-conversion' in l: continue
        m=re.match(r'(?:token-less\s+)?(\d+):',l); rows.setdefault(int(m[1]) if m else 0,[]).append(l)
    for i,s in enumerate(src.splitlines(),1):
        if i==1: continue
        r.append(f'{i:3} | {s}')
        for x in rows.get(i,[]): r.append(f'      {x}')
    for x in rows.get(0,[]): r.append('  ?? '+x)
    err=lambda t:[x for x in t.splitlines() if re.search(r'(error|warning|note|internal)',x) and 'generated' not in x]
    r.append(f'  kiln rc={k.returncode} '+' ;; '.join(e for e in err(k.stderr) if 'note' not in e))
    r.append(f'  gcc  rc={g.returncode} '+' ;; '.join(e for e in err(g.stderr) if 'note' not in e))
    return '\n'.join(r)
with cf.ThreadPoolExecutor(3) as ex:
    for o in ex.map(run,blocks): print(o)
