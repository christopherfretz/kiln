import subprocess,sys
K='$B/wp-5613-probes/r2/binE/kiln++'
cases=[("equal","p->nope","","struct Other { int nope; };"),("adl-equal","adl(p)","","constexpr int lda(S *) { return 1; }"),("adl-second","adl(p)","constexpr int adl(S *, int) { return 1; }","constexpr int adl(S *, int, int) { return 1; }"),("adl-fits","adl(p)","constexpr int adl(S *, int) { return 1; }","constexpr int adl(S *) { return 1; }")]
for n,b,before,between in cases:
  for two in (0,1):
    s=f"""namespace N {{ struct S; {before} }}
extern N::S *s;
template <class T> constexpr auto f(T *t) -> decltype([](auto *p) -> decltype({b}) {{ return 1; }}(t)) {{ return 1; }}
constexpr int f(...) {{ return 0; }}
template <class T> constexpr auto h(T *p) -> decltype({b}) {{ return 1; }}
constexpr int h(...) {{ return 0; }}
inline int early() {{ return f(s) + h(s); }}
namespace N {{ {between} }}
"""+("inline int late() { return f(s) + h(s); }\n" if two else "")
    open(f'two-{n}-{two}.cpp','w').write(s)
    for l in (22,19):
      p=subprocess.run([K,'-std=c++20','-fsyntax-only',f'-fclang-compat={l}','-fkiln-written-ref-keys','-fkiln-dump-written-refs',f'two-{n}-{two}.cpp'],capture_output=True,text=True,env={'KREV':'n'})
      for x in p.stdout.splitlines():
        if ' rows=' in x: print(n,two,l,p.returncode,x[10:24],x[x.index('#sig'):])
