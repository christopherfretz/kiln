#!/usr/bin/env python3
# dumpall.py <A kiln++> <B kiln++> <out>: every conformance test with its own std and args, levels 22 and 19:
# written-references dump alone, with keys, and the AST dump; exit status, stdout and stderr compared
import sys,re,os,subprocess,hashlib,concurrent.futures as cf
A,B,OUT=map(os.path.abspath,sys.argv[1:4]); R='$B/worktrees/wp-5610'; os.chdir(R)
only=sys.argv[4:]
fs=only or sorted(os.path.join(d,f) for d,_,n in os.walk('tests/conformance') for f in n if f.endswith(('.cpp','.c')) and 'Inputs' not in d.split('/'))
M={'refs':['-fkiln-written-refs','-fkiln-dump-written-refs'],'keys':['-fkiln-written-refs','-fkiln-written-ref-keys','-fkiln-dump-written-refs'],'ast':['-fdump-ast']}
def parse(f):
    s=open(f,errors='replace').read(); std=None; a=[]
    for l in s.splitlines():
        m=re.match(r'//@ (std|args|flags): *(.*)',l)
        if m:
            if m[1]=='std': std=std or m[2].split(',')[0].split()[0]
            else: a+=m[2].replace('%{test_dir}',os.path.dirname(f)).replace('%{gcc_toolchain}','$B/gcc16/usr/local').replace('%{libcxx_modules}','/usr/lib/llvm-22/share/libc++/v1').split()
    return std or ('c17' if f.endswith('.c') else 'c++26'),a
def run(k,l,std,a,m,f):
    x=[k,'-std='+std,'-fclang-compat=%d'%l]+a+M[m]+['-fsyntax-only',f]
    try: p=subprocess.run(x,capture_output=True,timeout=300,env={'PATH':os.environ['PATH'],'HOME':'/nonexistent'},cwd=R)
    except subprocess.TimeoutExpired: return ('timeout',b'',b'')
    return p.returncode,p.stdout,p.stderr
def job(t):
    f,l,m=t; std,a=parse(f); x=run(A,l,std,a,m,f); y=run(B,l,std,a,m,f)
    if x!=y:
        n=f.replace('/','_')+f'.{l}.{m}'
        for k,v in(('A',x),('B',y)): open(f'{OUT}/{n}.{k}','wb').write(b'rc=%s\n'%str(v[0]).encode()+v[1]+b'\n--stderr--\n'+v[2])
    return f,l,m,x==y,x[0],len(x[1])
os.makedirs(OUT,exist_ok=True)
T=[(f,l,m) for f in fs for l in(22,19) for m in M]; tot={}; 
with cf.ThreadPoolExecutor(6) as e, open(OUT+'/result.txt','w') as o:
    for f,l,m,same,rc,n in e.map(job,T):
        c=tot.setdefault((m,l),[0,0,0,0]); c[0]+=1; c[1]+=not same; c[2]+=rc!=0; c[3]+=n>0
        if not same: o.write(f'DIFF {f} {l} {m}\n'); o.flush()
    for k,c in sorted(tot.items()): o.write(f'{k[0]} {k[1]}: {c[0]} compared, {c[1]} different, {c[2]} exit non-zero with A, {c[3]} with output\n')
    o.write('DUMPSDONE\n')
