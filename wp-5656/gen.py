import os,sys,subprocess,json
from concurrent.futures import ThreadPoolExecutor
OUT=sys.argv[1]; os.makedirs(OUT,exist_ok=True)
G='$B/gcc16/usr/local/bin/g++'
COMP={'main':['$B/bin/main-301d44dbb/kiln++'],'c22':['clang++-22'],'c19':['clang++-19'],'g16':[G]}
if len(sys.argv)>2:
    for a in sys.argv[2:]:
        n,p=a.split('=',1); COMP[n]=[p]
if os.environ.get('ONLY'): COMP={k:v for k,v in COMP.items() if k in os.environ['ONLY'].split(',')}
KINDS=['vt','mvt','sm','ism','ls']
FORMS=['direct','paren','deref','member','arrow','sub','defarg','defarg_uncalled','dmi','lambda','genlambda','tdep','tnondep','tnondep_twice','tnondep_uncalled','globalvar',
 'sizeof','noexcept','decltype','sa_sizeof','sa_noexcept','tdep_sizeof','discarded',
 'plain','plain_defarg','plain_defarg_uncalled','plain_tnondep_uncalled','plain_discarded']
def prog(kind,ref,poly,form,bad):
    sub = form=='sub'
    ty = 'W' if sub else 'S'
    amp='&' if ref else ''
    init='mk<T>(T::nope)' if bad else 'mk<T>()'
    pre='#include <typeinfo>\nint hits;\nstruct S { %s int m = 1; }; struct D : S {}; struct W { S p; };\n'%('virtual ~S() {}' if poly else '')
    if ref: pre+='template<class T, class... X> %s &mk(X...) { ++hits; static %s d; return d; }\n'%(ty,'W' if sub else 'D')
    else: pre+='template<class T, class... X> %s mk(X...) { ++hits; return %s(); }\n'%(ty,ty)
    exp='D' if ref and poly and not sub else 'S'
    pre+='bool ok(const std::type_info &t) { return t == typeid(%s); }\n'%exp
    # exit: 0 ok no init run; 2 ok + one init; 4 more; +1 wrong type
    ret='int r(bool k) { return (k ? 0 : 1) + (hits > 1 ? 4 : hits * 2); }\n'
    pre+=ret
    obj=None
    if kind=='vt': pre+='template<class T> %s %sx = %s;\n'%(ty,amp,init); N,DN='x<int>','x<T>'
    elif kind=='mvt': pre+='struct M { template<class T> static inline %s %sx = %s; };\n'%(ty,amp,init); N,DN='M::x<int>','M::template x<T>'; DN='M::x<T>'; obj=('M','template x<int>')
    elif kind=='sm': pre+='template<class T> struct A { static %s %sx; };\ntemplate<class T> %s %sA<T>::x = %s;\n'%(ty,amp,ty,amp,init); N,DN='A<int>::x','A<T>::x'; obj=('A<int>','x')
    elif kind=='ism': pre+='template<class T> struct A { static inline %s %sx = %s; };\n'%(ty,amp,init); N,DN='A<int>::x','A<T>::x'; obj=('A<int>','x')
    elif kind=='ls': N=DN='x'
    e=N; g=''
    if form=='paren': e='(%s)'%N
    if form=='deref': e='*&%s'%N
    if form=='member':
        if not obj: return None
        e='a.%s'%obj[1]
    if form=='arrow':
        if not obj: return None
        e='pa->%s'%obj[1]
    if sub: e=N+'.p'
    T='typeid(%s)'%e
    decl='%s a; %s *pa = &a; (void)pa; '%(obj[0],obj[0]) if form in('member','arrow') else ''
    if form in('direct','paren','deref','member','arrow','sub'): body=decl+'return r(ok(%s));'%T
    elif form=='defarg':
        if kind=='ls': body='auto g = [](const std::type_info &t = %s) { return ok(t); }; return r(g());'%T
        else: g='bool g(const std::type_info &t = %s) { return ok(t); }\n'%T; body='return r(g());'
    elif form=='defarg_uncalled':
        if kind=='ls': return None
        g='bool g(const std::type_info &t = %s) { return true; }\n'%T; body='return r(true);'
    elif form=='dmi':
        if kind=='ls': return None
        g='struct Z { const std::type_info &t = %s; };\n'%T; body='Z z; return r(ok(z.t));'
    elif form=='lambda': body='auto l = []() -> bool { return ok(%s); }; return r(l());'%T
    elif form=='genlambda': body='auto l = [](auto) -> bool { return ok(%s); }; return r(l(0));'%T
    elif form.startswith('tdep') or form.startswith('tnondep'):
        if kind=='ls': return None
        n=DN if form.startswith('tdep') else N
        t='typeid(%s)'%n
        if form=='tdep_sizeof': t='(sizeof(%s) ? typeid(%s) : typeid(%s))'%(t,exp,exp)
        g='template<class T> bool f() { return ok(%s); }\n'%t
        body={'tnondep_twice':'return r(f<int>() & f<long>());','tnondep_uncalled':'return r(true);'}.get(form,'return r(f<int>());')
    elif form=='globalvar':
        if kind=='ls': return None
        g='const std::type_info &gv = %s;\n'%T; body='return r(ok(gv));'
    elif form=='sizeof': body='return r(sizeof(%s) != 0);'%T
    elif form=='noexcept': body='bool b = noexcept(%s); (void)b; return r(true);'%T
    elif form=='decltype': body='decltype(%s) t = typeid(int); (void)t; return r(true);'%T
    elif form=='sa_sizeof': body='static_assert(sizeof(%s) != 0); return r(true);'%T
    elif form=='sa_noexcept': body='static_assert(noexcept(%s) || true); return r(true);'%T
    elif form=='discarded': body='if constexpr (false) (void)%s; return r(true);'%T
    elif form=='plain': body='(void)&%s; return r(true);'%N
    elif form=='plain_defarg':
        if kind=='ls': return None
        g='bool g(const void *t = &%s) { return t; }\n'%N; body='return r(g());'
    elif form=='plain_defarg_uncalled':
        if kind=='ls': return None
        g='bool g(const void *t = &%s) { return t; }\n'%N; body='return r(true);'
    elif form=='plain_tnondep_uncalled':
        if kind=='ls': return None
        g='template<class T> bool f() { return &%s; }\n'%N; body='return r(true);'
    elif form=='plain_discarded': body='if constexpr (false) (void)&%s; return r(true);'%N
    if kind=='ls':
        return pre+'template<class T> int f() { static %s %sx = %s; %s }\nint main() { return f<int>(); }\n'%(ty,amp,init,body)
    return pre+g+'int main() { %s }\n'%body
env=dict(os.environ,LD_LIBRARY_PATH='$B/gcc16/usr/local/lib64')
def one(job):
    name,src,bad,cn=job
    f='%s/%s.cpp'%(OUT,name); o='%s/%s.%s.out'%(OUT,name,cn)
    c=COMP[cn]+['-std='+os.environ.get('STD','c++20'),'-w',f]+(['-fsyntax-only'] if bad else ['-o',o])
    p=subprocess.run(c,capture_output=True,text=True)
    if bad:
        if p.returncode==0: return 'no'
        return 'yes' if 'nope' in p.stderr or "'int'" in p.stderr or "‘int’" in p.stderr else 'ERR:'+p.stderr[:200]
    if p.returncode: return 'LINK' if 'undefined reference' in p.stderr else 'ERR:'+next((l for l in p.stderr.splitlines() if 'error' in l),p.stderr[:200])
    q=subprocess.run([o],env=env if cn=='g16' else os.environ); os.remove(o)
    return {0:'init0',2:'init1',-11:'SEGV'}.get(q.returncode,'rc%d'%q.returncode)
jobs=[]
for k in KINDS:
  for ref in(1,0):
    for poly in(1,0):
      for fm in FORMS:
        for bad in(0,1):
          s=prog(k,ref,poly,fm,bad)
          if s is None: continue
          name='%s-%s-%s-%s-%s'%(k,'ref' if ref else 'obj','poly' if poly else 'mono',fm,'bad' if bad else 'run')
          open('%s/%s.cpp'%(OUT,name),'w').write(s)
          for cn in COMP: jobs.append((name,s,bad,cn))
with ThreadPoolExecutor(10) as ex: res=list(ex.map(one,jobs))
d={}
for j,r in zip(jobs,res): d.setdefault(j[0],{})[j[3]]=r
json.dump(d,open(OUT+'/res.json','w'),indent=1)
print(len(d),'programs',len(jobs),'cells')
