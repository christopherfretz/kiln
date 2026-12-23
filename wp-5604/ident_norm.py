#!/usr/bin/env python3
"""ident.py MAIN PROTO OUT [allstd]: three-way byte comparison of dumps, diagnostics and IR:
main / prototype on / prototype off (KILN_STARTUP_SUMMARY=0). Prints differing (file, run)."""
import sys,os,re,glob,subprocess,shlex,concurrent.futures as cf,hashlib,collections,tempfile
MAIN,PROTO,OUT=sys.argv[1:4]
R='$B/worktrees/wp-5604/tests'
T=['--target=x86_64-unknown-linux-gnu']
RUNS={
 'diag':['-fsyntax-only'],
 'ast':['-fsyntax-only','-fdump-ast'],
 'refs':['-fsyntax-only','-fkiln-dump-written-refs'],
 'refs-keys':['-fsyntax-only','-fkiln-dump-written-refs','-fkiln-written-ref-keys'],
 'census':['-fsyntax-only','-fkiln-dump-written-ref-census'],
 'odr':['-fsyntax-only','-fkiln-dump-odr-uses'],
 'pp':['-fsyntax-only','-fkiln-dump-pp-record'],
 'decl-ext':['-fsyntax-only','-fkiln-dump-decl-extents'],
 'expr-ext':['-fsyntax-only','-fkiln-dump-expr-extents'],
 'stmt-ext':['-fsyntax-only','-fkiln-dump-stmt-extents'],
 'deduct':['-fsyntax-only','-fkiln-dump-deduction-inputs'],
 'fn-names':['-fsyntax-only','-fkiln-dump-fn-names'],
 'ir':['-S','-emit-llvm','-O0','-o','-'],
 'facts-ast':['-fsyntax-only','-fkiln-static-init-facts','-fdump-ast'],
}
def units():
    if len(sys.argv)>4:
        for l in open(sys.argv[4]):
            n,a=l.rstrip('\n').split('\t'); yield n,[x for x in shlex.split(a) if x!='-fsyntax-only' and x!='-w'],None
        return
    for f in sorted(glob.glob(R+'/conformance/**/*.cpp',recursive=True)):
        s=open(f,errors='replace').read(); m=re.search(r'^//@ std: *(\S+)',s,re.M); a=re.search(r'^//@ args: *(.*)',s,re.M)
        std=(m[1].split(',')[0].strip() if m else 'c++23')
        std=std if std.startswith(('c','g')) else 'c++'+std
        args=[]
        if a:
            a=[0,a[1].replace('%{test_dir}',os.path.dirname(f)).replace('%{gcc_toolchain}','/usr')]
            try: args=shlex.split(a[1])
            except ValueError: args=a[1].split()
        if any(x in ('-c','-S','-E') or '%' in x for x in args): args=[x for x in args if x not in('-c','-S','-E') and '%' not in x]
        yield os.path.relpath(f,R),['-std='+std]+args+[f],os.path.dirname(f)
def run(k,args,cwd,off):
    e=dict(os.environ)
    for v in list(e):
        if v.startswith('KILN_'): e.pop(v)
    if off: e['KILN_STARTUP_SUMMARY']='0'
    try: p=subprocess.run([k]+T+args,env=e,cwd=cwd,capture_output=True,timeout=300,stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired: return 'timeout',0
    o=p.stdout+b'\0'+p.stderr
    o=o.replace(os.path.dirname(k).encode(),b'KILN').replace(b'$B/worktrees/main-base/resource',b'RES').replace(b'$B/worktrees/wp-5604/resource',b'RES'); o=re.sub(rb'$T/[\w.-]+-[0-9a-f]{6}',b'TMP',o); o=re.sub(rb'kiln 1\.4\.0 \([0-9a-f]+\)',b'VER',o)
    return hashlib.sha1(o+str(p.returncode).encode()).hexdigest(),len(o),p.returncode
def job(j):
    n,a,cwd,rn=j; x=RUNS[rn]
    return n,rn,run(MAIN,x+a,cwd,0),run(PROTO,x+a,cwd,0),run(PROTO,x+a,cwd,1)
c=collections.Counter(); by=collections.Counter()
J=[(n,a,cwd,r) for n,a,cwd in units() for r in RUNS]
with cf.ThreadPoolExecutor(int(os.environ.get('NP','8'))) as ex, open(OUT,'w') as f:
    for n,rn,m,on,off in ex.map(job,J,chunksize=1):
        c[rn,'n']+=1; by[rn]+=on[1]
        if on[-1]==0: c[rn,'rc0']+=1
        if on!=off: c[rn,'on!=off']+=1; print('ON/OFF',rn,n,file=f,flush=True)
        if on!=m: c[rn,'on!=main']+=1; print('ON/MAIN',rn,n,file=f,flush=True)
for r in RUNS: print(r,'runs',c[r,'n'],'rc0',c[r,'rc0'],'bytes',by[r],'on!=off',c[r,'on!=off'],'on!=main',c[r,'on!=main'])
