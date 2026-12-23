# ir.py <target> <kilnbin> <level> [rowsfile] : per function, the ordered callees in the -O0 IR, clang against kiln
import re,subprocess,sys
from concurrent.futures import ThreadPoolExecutor
P='$B/wp-5610-probes/'; tgt,k,lv=sys.argv[1:4]; rf=sys.argv[4] if len(sys.argv)>4 else 'rows.txt'
inc=['-nostdinc++','-isystem',P+'inc']
def calls(cmd,n):
    r=subprocess.run(cmd+['-std=c++20','-w','--target='+tgt]+inc+['-O0','-S','-emit-llvm','-o','-',P+'t/'+n+'.cpp'],capture_output=True,text=True)
    if r.returncode: return None
    m={}; cur=None
    for l in r.stdout.splitlines():
        d=re.match(r'define .*?@("?[\w.$]+"?)\(',l)
        if d: cur=d[1]; m[cur]=[]
        elif l=='}': cur=None
        elif cur:
            c=re.search(r'\b(?:call|invoke) .*?@("?[\w.$]+"?)\(',l)
            if c and not c[1].startswith('llvm.'): m[cur].append(c[1])
    return m
def one(n): return n,calls(['clang++-'+lv],n),calls([k,'-fclang-compat='+lv],n)
rows=[l.split()[1] for l in open(P+rf)]
same=dif=0; rej=[]
with ThreadPoolExecutor(6) as ex:
    for n,a,b in ex.map(one,rows):
        if a is None or b is None: rej.append(f'{n}({"clang" if a is None else ""}{" kiln" if b is None else ""})'); continue
        cmp={f:c for f,c in a.items() if re.search(r'(ne|lt|le|gt|ge|eq|ss)(ERK|IiE|ES|E)',f) or f in('main','_Z1fv','_ZN1n1fEv')}
        bad=[(f,c,b.get(f)) for f,c in cmp.items() if b.get(f)!=c]
        if bad: dif+=1; print('DIFF',n,bad)
        else: same+=1
print('same',same,'diff',dif,'rejected by either',len(rej)); print(' '.join(rej))
