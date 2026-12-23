import subprocess,os,sys,re,collections
from concurrent.futures import ThreadPoolExecutor
B='__builtin_is_constant_evaluated()'; S=f'({B} ? 30 : 55)'
PRE='enum E { A, B1 = 3 };\nconstexpr double zero = 0.0;\n'
# (declaration before, initializer by result type, definition after)
SRC={
 # plain initializers, nothing late
 'inf':('','1.0 / zero > 1','') , 'nan':('','zero / zero != 0','') , 'enumr':('','(int)E(5) == 5',''),
 # the late function gives the value
 'f_inf':('constexpr double f(int = 5);','f() > 1','constexpr double f(int n) { return 1.0 / (n - 5); }'),
 'f_nan':('constexpr double f(int = 5);','f() != 0','constexpr double f(int n) { return zero / (n - 5); }'),
 'f_enum':('constexpr int f(int = 5);','f() == 5','constexpr int f(int n) { return (int)E(n); }'),
 'f_plain':('constexpr int f(int = 5);','f() == 5','constexpr int f(int n) { return n; }'),
 # a reader of a variable with such an initializer
 'rd_inf':('const double k = 1.0 / zero;','k > 1',''), 'rd_nan':('const double k = zero / zero;','k != 0',''),
 'rd_enum':('const int k = (int)E(5);','k == 5',''), 'rd_sinf':('static const double k = -1.0 / zero;','k < 1',''),
 # a reader of a variable defined later
 'rl_inf':('extern const double k;','k > 1','const double k = 1.0 / zero;'),
 'rl_enum':('extern const int k;','k == 5','const int k = (int)E(5);'),
 # a reader of a variable whose late function gives it
 'rf_inf':('constexpr double f(int = 5); extern const double k; const double k = f();','k > 1','constexpr double f(int n) { return 1.0 / (n - 5); }'),
 'rf_enum':('constexpr int f(int = 5); extern const int k; const int k = f();','k == 5','constexpr int f(int n) { return (int)E(n); }'),
}
CTX={
 'auto':'int g() {{ const int v = ({i}) ? {S} : 1; return v; }}',
 'arith':'int g() {{ const int v = ({i}) ? {S} : 1; return v + 1; }}',
 'inline':'inline int g() {{ const int v = ({i}) ? {S} : 1; return v; }}',
 'lam':'int g() {{ return [] {{ const int v = ({i}) ? {S} : 1; return v; }}(); }}',
 'tmpl':'template <class T> int t() {{ const T v = ({i}) ? {S} : 1; return v; }}\nint early = sizeof(t<int>());\nint g() {{ return t<int>(); }}',
 'dbl':'int g() {{ const double v = ({i}) ? {S} : 1; return (int)v; }}',
 'ref':'int g() {{ const int &v = ({i}) ? {S} : 1; return v; }}',
 'bcp':'int g() {{ const int v = ({i}) ? {S} : 1; return __builtin_constant_p(v) ? 30 : 55; }}',
 'cap':'int g() {{ const int v = ({i}) ? {S} : 1; auto l = [=] {{ return +v; }}; return l() + (sizeof(l) == 1 ? 100 : 0); }}',
 'sassert':'int g() {{ const int v = ({i}) ? {S} : 1; static_assert(v == 30); return v; }}',
 'chain':'int g() {{ const int v = ({i}) ? {S} : 1; const int w = v; return w; }}',
 'stat':'int g() {{ static const int v = ({i}) ? {S} : 1; return v; }}',
 'ns':'const int v = ({i}) ? {S} : 1;\nint g() {{ return v; }}',
 'autoreadns':'const int u = ({i}) ? {S} : 1;\nint g() {{ const int v = u; return v; }}',
}
P={}
for s,(a,i,z) in SRC.items():
    for c,t in CTX.items(): P[f'{s}.{c}']=PRE+a+'\n'+t.format(i=i,S=S)+'\n'+z+'\nint main() { return g(); }\n'
# the double itself, automatic and read by another variable
for s,e in (('inf','1.0 / zero'),('nan','zero / zero')):
    for c,t in {'d':'int g() {{ const double d = {e}; double r = d; return r > 1 ? 1 : 2; }}','di':'int g() {{ const double d = {e}; const int v = d > 1 ? {S} : 7; return v; }}',
      'sd':'int g() {{ static const double d = {e}; const int v = d > 1 ? {S} : 7; return v; }}','two':'const double d = {e};\ndouble r = d;\nint g() {{ const int v = d > 1 ? {S} : 7; const int w = r > 1 ? 3 : 4; return v + w; }}',
      'late':'extern const double d;\nint g() {{ const int v = d > 1 ? {S} : 7; return v; }}\nconst double d = {e};\ndouble r = d;'}.items():
        P[f'val_{s}.{c}']=PRE+t.format(e=e,S=S)+'\nint main() { return g(); }\n'
os.makedirs('p',exist_ok=True)
for n,s in P.items(): open(f'p/{n}.cpp','w').write(s)
K=sys.argv[1]
def shape(c,o,n):
    r=subprocess.run([*c,'--target=x86_64-unknown-linux-gnu','-std=c++20','-w',o,'-S','-emit-llvm',f'p/{n}.cpp','-o','-'],capture_output=True,text=True).stdout
    return (len(re.findall(r'^define .*__cxx_global_var_init',r,re.M)),len(re.findall('__cxa_guard_acquire\\(',r)))
def one(a):
    n,l,o=a; r=[]
    for c in ([f'clang++-{l}'],[K,f'-fclang-compat={l}']):
        x=f'$T/ub.{os.getpid()}.{n}.{l}{o}.{"k" if c[0]==K else "c"}'
        p=subprocess.run([*c,'--target=x86_64-unknown-linux-gnu','-std=c++20','-w',o,f'p/{n}.cpp','-o',x],capture_output=True,text=True)
        if p.returncode: r.append(('reject' if 'error: ' in p.stderr and 'panicked' not in p.stderr else 'CRASH',None))
        else: r.append((str(subprocess.run([x]).returncode),shape(c,o,n) if o=='-O0' else None)); os.unlink(x)
    return n,l,o,*r
J=[(n,l,o) for n in P for l in (22,19) for o in ('-O0','-O2')]
with ThreadPoolExecutor(8) as ex: res=list(ex.map(one,J))
ex=[r for r in res if r[3][0]!=r[4][0]]; sh=[r for r in res if r[3][0]==r[4][0] and r[3][1]!=r[4][1]]
print('both reject:',sorted({r[0]+'@'+str(r[1]) for r in res if r[3][0]==r[4][0]=='reject'}))
print(len(P),'programs',len(J),'runs; exit code differs',len(ex),'; only the initializer/guard count differs',len(sh))
for r in ex: print('EXIT',*r)
for r in sh: print('SHAPE',*r)
