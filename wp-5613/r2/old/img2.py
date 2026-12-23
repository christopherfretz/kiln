# img.py: per construct, module units that qualify for a declaration image: written by main / head, read by head from the image, against head's replay
import os,re,sys
exec(open('old.py').read().split("for n,(std,x,h,m) in P.items()")[0].replace("sys.argv[1:]","[]"))
pre='template <class T> T dv();\nstruct S { int size; };\n'; R1=['-freflection']
q='sizeof(int[requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1])'; nq=q.replace('[requires','[!requires')
C={
'partial-reflect':(R1,'template <class T, class = void> struct P { static constexpr int v = 0; };\ntemplate <class T> struct P<T, decltype((void)^^T::size)> { static constexpr int v = 1; };\n','P<S>::v'),
'whole':(R1,'template <class T> consteval bool w() { return ^^T::size == ^^S::size; }\n','w<S>()'),
'body':(R1,'template <class T> constexpr int w(T) { constexpr auto r = ^^T::size; return 1; }\n','w(S{})'),
'alias':([],f'template <class T> using al = decltype({nq});\n','sizeof(al<S>)'),
'default':([],f'template <class T, class = decltype({nq})> struct A {{ int x; }};\n','sizeof(A<S>)'),
'nttp':([],f'template <class T, decltype({nq}) N = 1> struct A {{ int x; }};\n','sizeof(A<S>)'),
'partial-req':([],f'template <class T, class = void> struct P {{ static constexpr int v = 0; }};\ntemplate <class T> struct P<T, decltype((void){q})> {{ static constexpr int v = 1; }};\n','P<S>::v'),
'deduce':([],f'template <class T> constexpr auto f(T t) -> decltype({q}) {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}\n','f(S{})'),
'offsetof':([],'template <class T, class = void> struct P { static constexpr int v = 0; };\ntemplate <class T> struct P<T, decltype((void)__builtin_offsetof(T, size))> { static constexpr int v = 1; };\n','P<S>::v'),
'closure':([],'template <class T, class = void> struct P { static constexpr int v = 0; };\ntemplate <class T> struct P<T, decltype((void)([](auto *p) -> decltype(p->size) { return 0; }(dv<T *>())))> { static constexpr int v = 1; };\n','P<S>::v'),
'fclosure':([],'template <class T> constexpr auto f(T t) -> decltype([](auto x) -> decltype(x.nope) { return 0; }(t)) { return 1; }\nconstexpr int f(...) { return 0; }\n','f(S{})'),
}
W=sys.argv[1:]
for n,(x,h,u) in C.items():
  for form in('call','size'):
    use={'call':f'export inline int use() {{ return {u}; }}\n','size':f'export struct U {{ int a[{u} + 1]; }};\n'}[form]; u2='use()' if form=='call' else 'sizeof(U)'
    exp=''.join('export '+l+'\n' if re.match('struct|template|inline|constexpr',l) and not re.match(r'template <class T> struct P<',l) else l+'\n' for l in (pre+h).splitlines())
    for lv in('22','19'):
      d=f'{R}/img2/{n}.{form}.{lv}'; os.makedirs(d,exist_ok=True)
      open(d+'/a.cppm','w').write('export module a;\n'+exp); open(d+'/m.cppm','w').write('export module m;\nexport import a;\n'+use); open(d+'/i.cpp','w').write(f'import m;\nint main() {{ return {u2} + ({u}); }}\n')
      for keys in(0,1):
        on=['-std=c++26']+x+['-fclang-compat='+lv,'-fkiln-written-refs']+['-fkiln-written-ref-keys']*keys
        for w in W:
          tag=f'{n} {form} {lv} keys={keys} {w}'; a0=go(d,w,on+['-fkiln-bmi-image','--precompile','a.cppm','-o',f'{w}{keys}a.pcm'])
          a=go(d,w,on+['-v','-fkiln-bmi-image',f'-fmodule-file=a={w}{keys}a.pcm','--precompile','m.cppm','-o',f'{w}{keys}.pcm']); g=re.search(r'with a declaration image of \d+|no declaration image: [^)\n]*',a[2])
          if a0[0] or a[0] or not g or g[0].startswith('no '): print(tag,'rc=%d,%d'%(a0[0],a[0]),a0[3]+a[3],(g[0] if g else a[2][-150:].replace('\n',' '))); continue
          D=on+['-fsyntax-only','-fkiln-dump-written-refs',f'-fmodule-file=a={w}{keys}a.pcm',f'-fmodule-file=m={w}{keys}.pcm','i.cpp']
          im=go(d,'head',D+['-fkiln-bmi-image']); rp=go(d,'head',D+['-fno-kiln-bmi-image']); A,B=set(un(rp[1])),set(un(im[1]))
          print(tag,'IMAGE','image rc=%d %s replay rc=%d %s'%(im[0],im[3],rp[0],rp[3]),'EQUAL' if A==B else 'DIFFERENT'); [print('    replay',l[:200]) for l in sorted(A-B)]; [print('    image ',l[:200]) for l in sorted(B-A)]
