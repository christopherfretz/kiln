# old.py: a PCH and a module image written by main, read by the final build under the same path and commit stamp, against the final build's own textual dump
import os,sys,subprocess,shutil,re,glob
R='$B/wp-5613-probes/r2/old'; BIN=R+'/bin'
T='--target=x86_64-unknown-linux-gnu'
P={
'reflect': ('c++26',['-freflection'],'''struct S { int size; };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)^^T::size)> { static constexpr int v = 1; };
template <class T> consteval bool whole() { return ^^T::size == ^^S::size; }
template <class T> consteval bool g() requires (^^T::size == ^^S::size) { return true; }
inline int use() { return P<S>::v; }
inline constexpr bool hw = whole<S>(), hg = g<S>();
''','struct S2 { int size; };\nint main() { return use() + P<S>::v + P<S2>::v + whole<S>() + g<S>(); }\n'),
'completed': ('c++20',[],'''template <class T> T dv();
struct S { int size; };
template <class T> using al = decltype(sizeof(int[!requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1]));
template <class T, class = decltype(sizeof(int[!requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1]))> struct A {};
inline int use() { al<S> x = 1; A<S> a; return x != 1; }
''','struct S2 {};\nint main() { al<S2> y = 0; A<S2> b; al<S> z = 0; A<S> c; return use() + y + z; }\n'),
'partial': ('c++20',[],'''template <class T> T dv();
struct S { int size; };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)sizeof(int[requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1]))> { static constexpr int v = 1; };
inline int use() { return P<S>::v; }
''','struct S2 {};\nint main() { return use() + P<S>::v + P<S2>::v; }\n'),
'offsetof': ('c++20',[],'''struct S { int a, b; };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)__builtin_offsetof(T, b))> { static constexpr int v = 1; };
inline int use() { return P<S>::v; }
''','struct S2 { int b; };\nint main() { return use() + P<S>::v + P<S2>::v; }\n'),
'deduce': ('c++20',[],'''template <class T> T dv();
struct S { int size; };
template <class T> constexpr auto f(T t) -> decltype(sizeof(int[requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1])) { return 1; }
constexpr int f(...) { return 0; }
template <class T> constexpr auto g(T t) -> decltype([](auto x) -> decltype(x.nope) { return 0; }(t)) { return 1; }
constexpr int g(...) { return 0; }
inline int use() { return f(S{}) + g(S{}); }
''','struct S2 {};\nint main() { return use() + f(S{}) + g(S{}) + f(S2{}) + g(S2{}); }\n'),
'closure': ('c++20',[],'''template <class T> T dv();
struct S { int size; };
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, decltype((void)([](auto *p) -> decltype(p->size) { return 0; }(dv<T *>())))> { static constexpr int v = 1; };
inline int use() { return P<int>::v; }
''','struct S2 {};\nint main() { return use() + P<int>::v + P<S>::v + P<S2>::v; }\n'),
}
P['twocalls']=(P['deduce'][0],[],P['deduce'][2].replace('f(S{}) + g(S{});','g(S{}) + g(S{}) + g(S{});'),P['deduce'][3])
def go(d,k,args):
    if os.path.lexists(R+'/kiln++'): os.remove(R+'/kiln++')
    shutil.copy2(BIN+'/'+k,R+'/kiln++'); os.utime(R+'/kiln++',(1700000000,1700000000))
    p=subprocess.run(['bash','-c','ulimit -c 0 -v 8388608; exec timeout 60 "$@"','x',R+'/kiln++',T,'-fno-crash-diagnostics']+args,cwd=d,capture_output=True,text=True)
    m=re.search(r'internal check failed[^\n]*|overflow[^\n]*',p.stderr); return p.returncode,p.stdout,p.stderr,(m[0][:110] if m else '')
un=lambda s:[l for l in s.splitlines() if ' discarded-only=' not in l]
for n,(std,x,h,m) in P.items():
  for lv in('22','19'):
    for keys in(False,True):
      d=f'{R}/{n}.{lv}.{"keys" if keys else "dump"}'; os.makedirs(d,exist_ok=True)
      for f,t in(('hdr.h',h),('text.cpp','#include "hdr.h"\n'+m),('pch.cpp','// the PCH\n'+m),('import.cpp','import m;\n'+m),('m.cppm','module;\nexport module m;\nexport extern "C++" {\n#include "hdr.h"\n}\n')): open(d+'/'+f,'w').write(t)
      on=['-std='+std]+x+['-fclang-compat='+lv,'-fkiln-written-refs']+(['-fkiln-written-ref-keys'] if keys else [])
      D=['-fsyntax-only','-fkiln-dump-written-refs']
      text=go(d,'head',on+D+['text.cpp'])
      for w in sys.argv[1:]:
        a=go(d,w,on+['-x','c++-header','hdr.h','-o',w+'.pch']); tag=f'{n} {lv} {"keys" if keys else "dump"} {w}'
        if a[0]: print(tag,'PCH: writer stops rc=%d %s'%(a[0],a[3]))
        else:
          r=go(d,'head',on+D+['-v','-include-pch',w+'.pch','pch.cpp']); st='restored' if 'snapshot matches; restoring it' in r[2] else 'NOT restored: '+' '.join(re.findall(r'[^\n]*(?:snapshot|differs)[^\n]*',r[2])[:1])[:140]
          show(tag+' PCH '+st,r,text,d,w+'.pch') if 0 else None
          A,B=set(un(text[1])),set(un(r[1])); print(tag,'PCH',st,'rc=%d'%r[0],r[3],'EQUAL' if A==B else 'DIFFERENT'); [print('    text only',l[:200]) for l in sorted(A-B)]; [print('    old pch  ',l[:200]) for l in sorted(B-A)]
        a=go(d,w,on+['-fkiln-bmi-image','--precompile','m.cppm','-o',w+'.pcm'])
        if a[0]: print(tag,'PCM: writer stops rc=%d %s'%(a[0],a[3]))
        else:
          r=go(d,'head',on+D+['-fkiln-bmi-image','-fmodule-file=m='+w+'.pcm','import.cpp'])
          A,B=set(un(text[1])),set(un(r[1])); print(tag,'PCM rc=%d'%r[0],r[3] or (r[2].strip()[:200] if r[0] else ''),'EQUAL' if A==B else 'DIFFERENT'); [print('    text only',l[:200]) for l in sorted(A-B)]; [print('    old pcm  ',l[:200]) for l in sorted(B-A)]
