#!/usr/bin/env python3
"""gen_arms.py <outdir>: every part of a declaration that can hold a closure whose scope is that declaration (F2), in every kind of template.
<set>-<entity>-<arm>-<inner>.c++20.cpp ; set L: the arm is in a lambda's own head/declarator/body, set E: in the head or declaration of the entity."""
import sys,os,re
O=sys.argv[1]; os.makedirs(O,exist_ok=True)
PRE='''template <class T> T dv();
struct S { using type = S; int size; };
template <int N> struct K { static constexpr int v = N; };
template <class T, class U> concept Any = true;
template <int = 0> struct D0 {};
template <class P> concept Has = requires(P p) { p->size; };
'''
# the inner closure over parameter class {X}; calls it with an X *
INNER={
 'con':   '[](auto *q) requires Has<decltype(q)> {{ return 1; }}(static_cast<{X} *>(nullptr))',
 'plain': '[]({X} *) {{ return 1; }}(static_cast<{X} *>(nullptr))',
 'gen':   '[](auto *q) -> decltype(sizeof(*q)) {{ return 1; }}(static_cast<{X} *>(nullptr))',
 'name':  '[](auto *q) -> decltype(q->size) {{ return 1; }}(static_cast<{X} *>(nullptr))',
 'head':  '[]<class Y, class W = decltype([](Y *q) -> decltype(q->size) {{ return 1; }})>(Y *q) -> decltype(q->size) {{ return 1; }}(static_cast<{X} *>(nullptr))',
}
def I(i,X): return INNER[i].format(X=X)
def ty(i,X): return f'decltype({I(i,X)})'
# lambda arms: (template head, parameters, after the parameters, body)
def LARM(i):
    X='X'
    return {
 'nttptype': (f'class X, {ty(i,X)} N = 1','X *p','','return 0;'),
 'nttpdef':  (f'class X, int N = {I(i,X)}','X *p','','return 0;'),
 'typedef':  (f'class X, class V = {ty(i,X)}','X *p','','return 0;'),
 'constr':   (f'class X> requires (sizeof({I(i,X)}) != 0','X *p','','return 0;'),
 'tyconstr': (f'class X, Any<{ty(i,X)}> V = int','X *p','','return 0;'),
 'tthead':   (f'class X, template <{ty(i,X)}> class TT = D0','X *p','','return 0;'),
 'param':    (f'class X',f'X *p, {ty(i,X)} n = 0','','return 0;'),
 'pardef':   (f'class X',f'X *p, int n = {I(i,X)}','','return 0;'),
 'ret':      (f'class X','X *p',f'-> {ty(i,X)}','return 0;'),
 'noexc':    (f'class X','X *p',f'noexcept(sizeof({I(i,X)}) != 0)','return 0;'),
 'trailreq': (f'class X','X *p',f'requires (sizeof({I(i,X)}) != 0)','return 0;'),
 'attr':     (f'class X',f'X *p, [[gnu::aligned(sizeof({I(i,X)}))]] int n = 0','','return 0;'),
 'base':     (f'class X','X *p','',f'struct L : K<sizeof({I(i,X)})> {{}}; return L{{}}.v;'),
 'localret': (f'class X','X *p','',f'struct L : K<sizeof({I(i,X)})> {{ int size; }}; return [](auto *l) -> decltype(l->size) {{ return 0; }}(static_cast<L *>(nullptr));'),
 'body':     (f'class X','X *p','',f'return sizeof({I(i,X)});'),
 }
def LAM(arm,i):
    h,p,a,b=LARM(i)[arm]
    head=f'<{h})' if arm=='constr' else f'<{h}>'
    return f'[]{head}({p}) {a} {{ {b} }}'
USE='{E}'
def ENT(c,cS):  # c: an expression over T calling the closure
    return {
 'fn':   f'template <class T> constexpr auto f(T *) -> decltype((void)({c}), 0) {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}\nconstexpr int a = f(static_cast<S *>(nullptr)), b = f(static_cast<int *>(nullptr)), d = f(static_cast<S *>(nullptr));',
 'cls':  f'template <class T> struct A : K<sizeof({c})> {{}};\nA<S> a;',
 'var':  f'template <class T> constexpr int V = sizeof({c});\nconstexpr int a = V<S>;',
 'alias':f'template <class T> using al = decltype((void)({c}), 0);\nal<S> a = 0, b = 0;',
 'part': f'template <class T, class = void> struct P {{ static constexpr int v = 0; }};\ntemplate <class T> struct P<T, decltype((void)({c}))> {{ static constexpr int v = 1; }};\nconstexpr int a = P<S>::v, b = P<int>::v;',
 'vpart':f'template <class T, class = void> constexpr int V = 0;\ntemplate <class T> constexpr int V<T, decltype((void)({c}))> = 1;\nconstexpr int a = V<S>, b = V<int>;',
 'expl': f'template <class T> struct P {{ static constexpr int v = 0; }};\ntemplate <> struct P<decltype({cS})> {{ static constexpr int v = 1; }};\nconstexpr int a = P<int>::v;',
 'expf': f'template <class T> constexpr int f(T) {{ return 0; }}\ntemplate <> constexpr int f(K<sizeof({cS})>) {{ return 1; }}\nconstexpr int a = f(1);',
 'mem':  f'template <class U> struct M {{ template <class T> static constexpr auto f(T *) -> decltype((void)({c}), 0) {{ return 1; }} static constexpr int f(...) {{ return 0; }} }};\nconstexpr int a = M<int>::f(static_cast<S *>(nullptr)), b = M<int>::f(static_cast<int *>(nullptr));',
 'mpart':f'template <class U> struct M {{ template <class T, class = void> struct P {{ static constexpr int v = 0; }}; template <class T> struct P<T, decltype((void)({c}))> {{ static constexpr int v = 1; }}; }};\nconstexpr int a = M<int>::template P<S>::v, b = M<char>::template P<int>::v;',
 'conc': f'template <class T> concept C = requires {{ {c}; }};\nconstexpr int a = C<S>, b = C<int>;',
 }
# entity arms: the closure is written in the entity's own head or declaration
def EARM(i):
    x=I(i,'T'); t=ty(i,'T'); g=I('name','T')
    heads={'nttptype':f'class T, {t} N = 1','nttpdef':f'class T, int N = {x}','typedef':f'class T, class V = {t}','tyconstr':f'class T, Any<{t}> V = int','tthead':f'class T, template <{t}> class TT = D0'}
    out={}
    for a,h in heads.items():
        out[f'fn-{a}']=f'template <{h}> constexpr auto f(T *) -> decltype((void)({g}), 0) {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}\nconstexpr int a = f(static_cast<S *>(nullptr)), b = f(static_cast<int *>(nullptr));'
        out[f'cls-{a}']=f'template <{h}> struct A : K<sizeof({g})> {{}};\nA<S> a;'
        out[f'var-{a}']=f'template <{h.replace(" V = "," W = ").replace("> V = ","> W = ")}> constexpr int V = sizeof({g});\nconstexpr int a = V<S>;'
        out[f'alias-{a}']=f'template <{h}> using al = decltype((void)({g}), 0);\nal<S> a = 0;'
    r=f'requires (sizeof({x}) != 0)'
    out['fn-constr']=f'template <class T> {r} constexpr auto f(T *) -> decltype((void)({g}), 0) {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}\nconstexpr int a = f(static_cast<S *>(nullptr)), b = f(static_cast<int *>(nullptr));'
    out['fn-trailreq']=f'template <class T> constexpr auto f(T *) -> decltype((void)({g}), 0) {r} {{ return 1; }}\nconstexpr int f(...) {{ return 0; }}\nconstexpr int a = f(static_cast<S *>(nullptr));'
    out['fn-noexc']=f'template <class T> constexpr auto f(T *) noexcept(sizeof({x}) != 0) -> decltype((void)({g}), 0) {{ return 1; }}\nconstexpr int a = noexcept(f(static_cast<S *>(nullptr)));'
    out['fn-param']=f'template <class T> constexpr auto f(T *, {t} n) -> decltype((void)({g}), 0) {{ return 1; }}\nconstexpr int a = f(static_cast<S *>(nullptr), 1);'
    out['fn-pardef']=f'template <class T> constexpr auto f(T *, int n = {x}) -> decltype((void)({g}), 0) {{ return 1; }}\nconstexpr int a = f(static_cast<S *>(nullptr));'
    out['fn-attr']=f'template <class T> constexpr auto f(T *, [[gnu::aligned(sizeof({x}))]] int n = 0) -> decltype((void)({g}), 0) {{ return 1; }}\nconstexpr int a = f(static_cast<S *>(nullptr));'
    out['cls-constr']=f'template <class T> {r} struct A : K<sizeof({g})> {{}};\nA<S> a;'
    out['cls-attr']=f'template <class T> struct alignas(sizeof({x}) * 4) A : K<sizeof({g})> {{}};\nA<S> a;'
    out['var-constr']=f'template <class T> {r} constexpr int V = sizeof({g});\nconstexpr int a = V<S>;'
    out['alias-constr']=f'template <class T> {r} using al = decltype((void)({g}), 0);\nal<S> a = 0;'
    out['part-constr']=f'template <class T, class = void> struct P {{ static constexpr int v = 0; }};\ntemplate <class T> {r} struct P<T, decltype((void)({g}))> {{ static constexpr int v = 1; }};\nconstexpr int a = P<S>::v;'
    out['part-nttptype']=f'template <class T, class = void> struct P {{ static constexpr int v = 0; }};\ntemplate <class T, {t} N> struct P<T *, K<N>> : K<sizeof({g})> {{ }};\nconstexpr int a = P<S *, K<1>>::v;'
    out['vpart-constr']=f'template <class T, class = void> constexpr int V = 0;\ntemplate <class T> {r} constexpr int V<T, decltype((void)({g}))> = 1;\nconstexpr int a = V<S>;'
    out['part-value']=f'template <class T, int = 1> struct P {{ static constexpr int v = 0; }};\ntemplate <class T> struct P<T, {x}> {{ static constexpr int v = 1; }};\nconstexpr int a = P<S>::v;'
    out['vpart-value']=f'template <class T, int = 1> constexpr int V = 0;\ntemplate <class T> constexpr int V<T, {x}> = 1;\nconstexpr int a = V<S>;'
    out['cls-tparam-in-partial']=f'template <class T, class = void> struct P {{ static constexpr int v = 0; }};\ntemplate <class T> struct P<T, decltype((void)([]<class X, {ty(i,"X")} N = 1>(X *p) -> decltype(p->size) {{ return 0; }}(dv<T *>())))> {{ static constexpr int v = 1; }};\nconstexpr int a = P<S>::v, b = P<int>::v;'
    return out
n=0
for i in INNER:
    for arm in LARM(i):
        l=LAM(arm,i)
        for e,t in ENT(f'{l}(dv<T *>())',f'{l}(static_cast<S *>(nullptr))').items():
            open(f'{O}/L-{e}-{arm}-{i}.c++20.cpp','w').write(PRE+t+'\n'); n+=1
            if arm in ('pardef','noexc','base','localret','body') and i in ('name','head','con') and 'int>' in t.split('constexpr int a')[-1]+'int>':
                # valid for S alone: the name is not in the immediate context
                u=re.sub(r', b = [^;]*?(, d = |;)',lambda m:m.group(1),t)
                open(f'{O}/L-{e}-{arm}-{i}-S.c++20.cpp','w').write(PRE+u+'\n'); n+=1
    for k,t in EARM(i).items():
        open(f'{O}/E-{k}-{i}.c++20.cpp','w').write(PRE+t+'\n'); n+=1
print(n)
