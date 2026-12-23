import subprocess
lost="sizeof(int[requires { dv<T *>()->T::nope::~nope(); } ? 1 : -1])"
for n,r in(("lost","[](auto) -> decltype(%s) { return 0; }(t)"%lost),("member","[](auto x) -> decltype(x.nope) { return 0; }(t)"),("twin",lost)):
  for c in(1,2,3):
    open(f'sh/pin-{n}{c}.cpp','w').write(f"template <class T> T dv();\nstruct S {{ using type = S; }};\ntemplate <class T> constexpr auto f(T t) -> decltype({r}) {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}\ninline int use() {{ return {' + '.join(['f(S{})']*c)}; }}\n")
    for K in('binE/kiln++','$B/bin/main-15068a2d8/kiln++'):
      p=subprocess.run([K,'-std=c++20','-fsyntax-only','-fkiln-written-ref-keys','-fkiln-dump-written-refs',f'sh/pin-{n}{c}.cpp'],capture_output=True,text=True,env={'KREV':'n'})
      print(n,c,p.returncode,[x[x.index('#sig'):] for x in p.stdout.splitlines() if ' rows=' in x and 'deduce:f(' in x], p.stderr[:200])
