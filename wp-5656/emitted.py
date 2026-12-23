# emitted.py <head kiln++> [std]: variables of the 500 run programs defined in the object, and those whose guarded initializer initializes nothing
import subprocess,sys,re,glob,collections
from concurrent.futures import ThreadPoolExecutor
STD=sys.argv[2] if len(sys.argv)>2 else 'c++20'
C={'main':'$B/bin/main-301d44dbb/kiln++','base':'$B/bin/wp5599-c3-release/kiln++','head':sys.argv[1],'c22':'clang++-22','c19':'clang++-19'}
def one(a):
    f,n=a; p=subprocess.run([C[n],'--target=x86_64-unknown-linux-gnu','-std='+STD,'-w','-S','-emit-llvm','-o','-',f],capture_output=True,text=True)
    if p.returncode: return f,n,None,None
    d=set(re.findall(r'^@(_Z(?!T|GV|Z)\w+) = (?!external|available)[^\n]*\bglobal\b',p.stdout,re.M)); e=set()
    for m in re.finditer(r'^define internal void @__cxx_global_var_init[^\n]*comdat\(\$(\w+)\)[^\n]*\{\n(.*?)^\}',p.stdout,re.M|re.S):
        b=[l for l in m[2].splitlines() if (' call ' in l and '__cxa_atexit' not in l) or (' store ' in l and '@_ZGV' not in l)]
        if not b: e.add(m[1])
    return f,n,d,e
fs=sorted(glob.glob('m/*-run.cpp'))
R=collections.defaultdict(dict)
with ThreadPoolExecutor(10) as ex:
    for f,n,d,e in ex.map(one,[(f,n) for f in fs for n in C]): R[f][n]=(d,e)
print(len(fs),'programs',STD)
for n in C: print(n,'no IR',sum(R[f][n][0] is None for f in fs),'variables',sum(len(R[f][n][0] or ()) for f in fs),'programs with an empty copy',sum(bool(R[f][n][1]) for f in fs))
for a,b in (('head','main'),('head','base'),('main','head'),('base','head'),('head','c22'),('c22','head')):
    x=[f for f in fs if (R[f][a][1] or set())-(R[f][b][1] or set())]; y=[f for f in fs if (R[f][a][0] or set())-(R[f][b][0] or set())]
    g=lambda l: dict(collections.Counter(re.sub(r'm/(\w+-\w+-\w+)-(\w+)-run.cpp',r'\2',f) for f in l))
    print(f'empty copy in {a}, not in {b}: {len(x)}',g(x)); print(f'variable emitted in {a}, not in {b}: {len(y)}',g(y))
