import subprocess,itertools,os,sys
from concurrent.futures import ThreadPoolExecutor
B='__builtin_is_constant_evaluated()'
S=f'({B} ? 30 : 55)'
H='enum E { A, B1 = 3 };\n'
P={}
def add(n,body,run='g()'): P[n]=H+body+f'\nint run() {{ return {run}; }}\nint main() {{ return run(); }}\n'
for t,i in (('double',f'(double)E(5) + {S}'),('int',f'(int)E(5) + {S}'),('bool',f'(int)E(5) + {S} == 35'),('long long',f'(long long)E(5) + {S}'),('float',f'(float)E(5) + {S}')):
    k=t.replace(' ','')
    r='v ? 35 : 60' if t=='bool' else '(int)v'
    for q in ('const','','const volatile'):
        qn={'const':'c','':'n','const volatile':'cv'}[q]
        add(f'{k}_{qn}_ret',f'int g() {{ {q} {t} v = {i}; return {r}; }}')
        add(f'{k}_{qn}_inline',f'inline int g() {{ {q} {t} v = {i}; return {r}; }}')
        add(f'{k}_{qn}_lambda',f'int g() {{ return []() -> int {{ {q} {t} v = {i}; return {r}; }}(); }}')
        add(f'{k}_{qn}_tmpl',f'template <class T> int g() {{ {q} {t} v = {i}; return {r}; }}','g<int>()')
        if t!='bool': add(f'{k}_{qn}_arith',f'int g() {{ {q} {t} v = {i}; return (int)(v + 1) + (v < 50 ? 100 : 0); }}')
        add(f'{k}_{qn}_early',f'int g() {{ {q} {t} v = {i}; int k = sizeof(v + 0); return {r}; }}')
        add(f'{k}_{qn}_addr',f'int g() {{ {q} {t} v = {i}; auto *p = &v; return ({r.replace("v","*p",1)}); }}')
add('int_bcp',f'int g() {{ const int v = (int)E(5) + {S}; return __builtin_constant_p(v) ? 30 : 55; }}')
add('int_vla',f'int g() {{ const int v = (int)E(5) + {S}; int a[v]; return sizeof a / sizeof *a; }}')
add('int_cap',f'int g() {{ const int v = (int)E(5) + {S}; auto l = [=] {{ return +v; }}; return l() + (sizeof(l) == 1 ? 100 : 0); }}')
add('int_nocap',f'int g() {{ const int v = (int)E(5) + {S}; auto l = [] {{ return +v; }}; return l(); }}')
add('int_sassert',f'int g() {{ const int v = (int)E(5) + {S}; static_assert(v == 35); return v; }}')
add('int_targ',f'template <int N> int h() {{ return N; }}\nint g() {{ const int v = (int)E(5) + {S}; return h<v>(); }}')
add('enum_c',f'int g() {{ const E v = E({B} ? 5 : 2); return (int)v; }}')
add('enum_c2',f'int g() {{ const E v = E(5); return (int)v + {S}; }}')
add('chain',f'int g() {{ const int v = (int)E(5) + {S}; const int w = v; const double d = w; return (int)d; }}')
add('ref',f'int g() {{ const int &v = (int)E(5) + {S}; return v; }}')
add('refd',f'int g() {{ const double &v = (double)E(5) + {S}; return (int)v; }}')
add('agg',f'struct Q {{ int q; }};\nint g() {{ const Q v{{(int)E(5) + {S}}}; return v.q; }}')
add('arr',f'int g() {{ const int v[2] = {{(int)E(5) + {S}, 1}}; return v[0]; }}')
add('ptr',f'int a[80];\nint g() {{ const int *const v = a + (int)E(5) + {S}; return v - a; }}')
add('expr',f'int g() {{ return (int)E(5) + {S}; }}')
add('ifc',f'int g() {{ if ((int)E(5) + {S} == 35) return 35; return 60; }}')
add('static_d',f'int g() {{ static const double v = (double)E(5) + {S}; return (int)v; }}')
os.makedirs('p',exist_ok=True)
for n,s in P.items(): open(f'p/{n}.cpp','w').write(s)
K=sys.argv[1]
def one(a):
    n,l,o=a; r=[]
    for c in ([f'clang++-{l}'],[K,f'-fclang-compat={l}']):
        x=f'$T/enum.{n}.{l}{o}.{"k" if c[0]==K else "c"}'
        p=subprocess.run([*c,'--target=x86_64-unknown-linux-gnu','-std=c++20','-w',o,f'p/{n}.cpp','-o',x],capture_output=True,text=True)
        if p.returncode: r.append('reject' if 'error: ' in p.stderr and 'panicked' not in p.stderr else 'CRASH')
        else: r.append(str(subprocess.run([x]).returncode)); os.unlink(x)
    return n,l,o,*r
J=[(n,l,o) for n in P for l in (22,19) for o in ('-O0','-O2')]
bad=0
with ThreadPoolExecutor(6) as ex:
    res=list(ex.map(one,J))
for r in res:
    if r[3]!=r[4]: bad+=1; print('DIFF',*r)
print(len(P),'programs',len(J),'runs',bad,'differ')
json={r[:3]:r[3:] for r in res}
print({n:json[n,22,'-O0'][0]+'/'+json[n,19,'-O0'][0] for n in P if json[n,22,'-O0'][0]!=json[n,19,'-O0'][0]})
