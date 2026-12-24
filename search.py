#!/usr/bin/env python3
"""search.py <directory> <name>=<kiln++>... : programs whose clause names something that a specialization changes.

Writes each program for five forms (auto parameter, generic lambda, constructor, written head, concept) into <directory>,
compiles it at levels 22 and 19 with and without -DFLIP, and prints one line per program and form:
  FALSE   the answer changes and alias:A is certified both times: a false certificate
  ok      the answer changes and at least one of the two is not certified
  NOFLIP  the answer does not change (a stated loss if it is not certified)
  ERR     a compile failed
The two digits are the certificates without and with -DFLIP.

Environment: BESIDE=1 writes `Any<T> && ` before the clause; FORMS=auto,concept limits the forms; JOBS (default 6).
"""
import concurrent.futures, os, re, subprocess, sys

PRELUDE = 'template<class> struct Tr { using type = int; };\ntemplate<class T> constexpr int n = 4;\ntemplate<class> struct Y { using t = int; static constexpr int k = 4; static constexpr int fk() { return 4; } };\n#ifdef FLIP\ntemplate<> struct Tr<int> { using type = char; };\ntemplate<> constexpr int n<int> = 1;\ntemplate<> struct Y<int> { using t = char; static constexpr int k = 1; static constexpr int fk() { return 1; } };\n#endif\nusing TI = typename Tr<int>::type;\n'
# name, declarations beside the clause, clause (@ is the parameter's type)
NAMED = [
('enumerator','enum H { h = n<int> };','h == 4'),
('enumerator of scoped','enum class H { h = n<int> };','int(H::h) == 4'),
('variable','constexpr int nn = n<int>;','nn == 4'),
('variable typed','constexpr TI nt = 1;','sizeof(nt) == 4'),
('variable auto','constexpr auto na = TI(1);','sizeof(na) == 4'),
('object member','struct O { int i = n<int>; }; constexpr O o;','o.i == 4'),
('object fn','struct O { constexpr int f() const { return n<int>; } }; constexpr O o;','o.f() == 4'),
('object conv','struct O { constexpr operator int() const { return n<int>; } }; constexpr O o;','o == 4'),
('function','constexpr int k() { return n<int>; }','k() == 4'),
('function type','TI k();','sizeof(k()) == 4'),
('function auto','constexpr auto k() { return TI(1); }','sizeof(k()) == 4'),
('function noexcept','void k() noexcept(n<int> == 4);','noexcept(k())'),
('function default arg','constexpr int k(int i = n<int>) { return i; }','k() == 4'),
('static fn','struct S { static constexpr int k() { return n<int>; } };','S::k() == 4'),
('static var','struct S { static constexpr int k = n<int>; };','S::k == 4'),
('base static var','struct S : Y<int> {};','S::k == 4'),
('base static fn','struct S : Y<int> {};','S::fk() == 4'),
('base type','struct S : Y<int> {};','sizeof(S::t) == 4'),
('member type','struct S { using t = TI; };','sizeof(S::t) == 4'),
('spec member type','','sizeof(typename Y<int>::t) == 4'),
('spec static','','Y<int>::k == 4'),
('spec fn','','Y<int>::fk() == 4'),
('var template','','n<int> == 4'),
('typedef','','sizeof(TI) == 4'),
('typedef align','','alignof(TI) == 4'),
('enum','enum G : TI {};','sizeof(G) == 4'),
('enum align','enum G : TI {};','alignof(G) == 4'),
('enum trait','enum G : TI {};','__is_same(__underlying_type(G), int)'),
('enum convert','enum G : TI {}; struct A2 { A2(int &); }; ','sizeof(G[2]) == 8'),
('enum array ptr','enum G : TI {};','sizeof(*(G *)nullptr) == 4'),
('class layout','struct K { TI t; };','sizeof(K) == 4'),
('class base','struct K : Y<int> {}; struct M : Y<int> { int m; };','__is_base_of(Y<int>, K) && K::k == 4'),
('class trait','template<class> struct Z {};\n#ifdef FLIP\ntemplate<> struct Z<int> { int i; };\n#endif\nstruct K : Z<int> {};','__is_empty(K)'),
('class convertible','struct B {}; template<class> struct Z : B {};\n#ifdef FLIP\ntemplate<> struct Z<int> {};\n#endif\nstruct K : Z<int> {};','__is_convertible(K *, B *)'),
('class noexcept','template<class> struct Z { Z() noexcept; };\n#ifdef FLIP\ntemplate<> struct Z<int> { Z(); };\n#endif\nstruct K : Z<int> {};','noexcept(K())'),
('class destroyed','template<class> struct Z { ~Z(); };\n#ifdef FLIP\ntemplate<> struct Z<int> {};\n#endif\nstruct K : Z<int> {};','!__has_trivial_destructor(K)'),
('alias template','template<class T> using Al = TI;','sizeof(Al<@>) == 4'),
('alias template dep','template<class T> using Al = typename Tr<T>::type;','sizeof(Al<int>) == 4'),
('default arg class','template<class T, class U = TI> struct Z { U u; };','sizeof(Z<@>) == 4'),
('default arg var','template<class T, class U = TI> constexpr int zv = sizeof(U);','zv<@> == 4'),
('default arg concept','template<class T, class U = TI> concept Zc = sizeof(U) == 4;','Zc<@>'),
('default arg fn','template<class T, class U = TI> constexpr int zf() { return sizeof(U); }','zf<@>() == 4'),
('default value arg','template<class T, int I = n<int>> struct Z { char c[I]; };','sizeof(Z<@>) == 4'),
('concept named','enum G : TI {}; template<class T> concept Kq = sizeof(T) == 4;','Kq<G>'),
('concept inner','template<class T> concept Kq = sizeof(typename Tr<T>::type) == 4;','Kq<int>'),
('concept closed inner','enum G : TI {}; template<class T> concept Kq = sizeof(G) == 4;','Kq<@>'),
('concept inner beside','enum G : TI {}; template<class T> concept Kq = Any<T> && sizeof(G) == 4;','Kq<@>'),
('class tmpl static','enum G : TI {}; template<class T> struct Q { static constexpr bool value = sizeof(G) == 4; };','Q<@>::value'),
('class tmpl trait','template<class> struct W {}; template<class T> struct Q { static constexpr bool value = __is_empty(T); };\n#ifdef FLIP\ntemplate<> struct Q<int> { static constexpr bool value = true; };\n#endif','!Q<@>::value'),
('fn template','template<class T> constexpr int ft() { return n<int>; }','ft<@>() == 4'),
('fn template type','template<class T> TI ft();','sizeof(ft<@>()) == 4'),
('fn template auto','template<class T> constexpr auto ft() { return TI(1); }','sizeof(ft<@>()) == 4'),
('fn of arg','constexpr int ov(int) { return n<int>; }','ov(@()) == 4'),
('fn of arg type','TI ov(int);','sizeof(ov(@())) == 4'),
('fn of arg req','TI ov(int);','requires (@ v) { requires sizeof(ov(v)) == 4; }'),
('fn of arg default','constexpr int ov(int, int i = n<int>) { return i; }','ov(@()) == 4'),
('fn of arg noexcept','void ov(int) noexcept(n<int> == 4);','noexcept(ov(@()))'),
('fn of arg param','struct A1 {}; template<class> struct Pc { using t = int; };\n#ifdef FLIP\ntemplate<> struct Pc<int> { using t = A1; };\n#endif\nvoid ov(typename Pc<int>::t);','requires (@ v) { ov(v); }'),
('enum param of req','enum G : TI {};','requires (@ v, G g) { requires sizeof(g) == 4; }'),
('enum type req','enum G : TI {}; template<class T> concept F4 = sizeof(T) == 4;','requires (@ v, G g) { { g } -> F4b; }'.replace('F4b','Any')+' && sizeof(G) == 4'),
('return constraint','TI ov(int); template<class T, class U> concept Sm = __is_same(T, U);','requires (@ v) { { ov(v) } -> Sm<int>; }'),
('cast enum','enum G : TI {};','sizeof((G)@()) == 4'),
('decltype var','constexpr TI nt = 1;','__is_same(decltype(nt), const int)'),
('decltype fn arg','TI ov(int);','__is_same(decltype(ov(@())), int)'),
('trait with arg','enum G : TI {};','__is_same(__underlying_type(G), @)'),
('trait class arg','struct K { TI t; };','__is_same(decltype(K::t), @)'),
('trait convert arg','struct A1 {}; template<class> struct Pc { using t = int; };\n#ifdef FLIP\ntemplate<> struct Pc<int> { using t = A1; };\n#endif\nstruct K { operator typename Pc<int>::t(); };','__is_convertible(K, @)'),
('sizeof arr of arg','','sizeof(@[n<int>]) == 16'),
('sizeof cls arg val','template<class T, int I> struct Z { char c[I]; };','sizeof(Z<@, n<int>>) == 4'),
('enumerator in arg','enum H { h = n<int> }; template<class T, int I> struct Z { char c[I]; };','sizeof(Z<@, h>) == 4'),
('enumerator cmp size','enum H { h = n<int> };','sizeof(@) == h'),
('variable cmp size','constexpr int nn = n<int>;','sizeof(@) == nn'),
('variable extern ref','extern TI et;','sizeof(et) == 4'),
('operator','struct O {}; constexpr int operator+(O, int) { return n<int>; }','O() + @() == 4'),
('operator type','struct O {}; TI operator+(O, int);','sizeof(O() + @()) == 4'),
('udl','constexpr int operator""_k(unsigned long long) { return n<int>; }','1_k == 4'),
('namespace alias','namespace N1 { constexpr int v = n<int>; } namespace N2 = N1;','N2::v == 4'),
('using decl','namespace N1 { constexpr int v = n<int>; } using N1::v;','v == 4'),
('deduction','template<class T> struct Dg { T t; }; template<class T> Dg(T) -> Dg<TI>;','sizeof(Dg{@()}) == 4'),
('lambda','','[] { return n<int>; }() == 4'),
('new enum','struct K { TI t; constexpr K() : t() {} };','requires (@ v) { new K; requires sizeof(K) == 4; }'),
('pack size','template<class... T> struct Pk { static constexpr int s = n<int>; };','Pk<@>::s == 4'),
('conditional bound','','sizeof(@) == (n<int> == 4 ? 4 : 1)'),
('concept deep','enum G : TI {}; template<class T> concept K0 = sizeof(G) == 4; template<class T> concept K1 = Any<T> && K0<T>; template<class T> concept K2 = K1<T> || !Any<T>;','K2<@>'),
('noexcept op','constexpr int k() noexcept(n<int> == 4) { return 1; }','noexcept(sizeof(@) + k())'),
('ternary','','(n<int> == 4 ? true : false)'),
('trait alias arg','','__is_same(TI, @)'),
('plain (stated loss)','','sizeof(@) > 0'),
('two params','enum G : TI {}; template<class T, class U> concept C2 = sizeof(U) == 4;','C2<@, G>'),
]

Y='template<class> struct Tr { using type = int; };\n#ifdef FLIP\ntemplate<> struct Tr<int> { using type = char; };\n#endif\nenum G : typename Tr<int>::type {};\n'
S='template<class T, class U> constexpr bool same_v = __is_same(T, U);\ntemplate<class T, class U> concept Same = same_v<T, U>;\nstruct P {};\n#ifdef FLIP\ntemplate<> constexpr bool same_v<P, int> = true;\n#endif\n'
E='template<class T> constexpr int n = 4;\n#ifdef FLIP\ntemplate<> constexpr int n<int> = 1;\n#endif\nstruct E { int i = 0; constexpr E() { i = n<int>; } };\n'
D='struct Em {}; struct Bb { int b; };\n#ifdef FLIP\ntemplate<class T> struct Tr { using type = Em; };\n#else\ntemplate<class T> struct Tr { using type = Bb; };\n#endif\ntemplate<class T> struct D : Tr<T>::type { D() = default; D(const D &) = default; };\ntemplate<class T> constexpr bool empty_v = __is_empty(T);\n'
N='#ifdef FLIP\ntemplate<class T> struct Y { Y() noexcept(false); Y(const Y &); };\n#else\ntemplate<class T> struct Y { Y() noexcept; Y(const Y &) noexcept; };\n#endif\n'
# the known gaps: name, declarations, clause, template argument
GAPS = [('WP-6056 named enum',Y,'sizeof(G) == 4','int'),('WP-6056 beside Any',Y,'Any<@> && sizeof(G) == 4','int'),
 ('WP-6056 beside size',Y,'sizeof(@) > 0 && sizeof(G) == 4','int'),
 ('WP-6056 class','template<class> struct Y {};\n#ifdef FLIP\ntemplate<> struct Y<int> { int a[2]; };\n#endif\nstruct K : Y<int> {};\n','Any<@> && sizeof(K) == 1','int'),
 ('WP-6079 same_v',S,'Same<@, int>','P'),('WP-6096 ctor',E,'@().i == 4','E'),('WP-6096 beside Any',E,'Any<@> && @().i == 4','E'),
 ('WP-5834 empty_v',D,'!empty_v<@>','D<int>'),('WP-5834 noexcept',N,'Any<@> && noexcept(@())','Y<int>'),
 ('WP-5834 static_cast',D,'Any<@> && requires (@ *p) { static_cast<Bb *>(p); }','D<int>')]

def prog(h,c):
    a='V' if h in('written','concept') else 'decltype(u)'; c=c.replace('@',a); t='template<class T> using A = int[sizeof(f(DV<T>()))];\n'
    return {'auto':f'char (&f(auto u))[2] requires ({c});\nchar (&f(...))[1];\n'+t,
     'lambda':f'using Lam = decltype([](auto u) -> char (&)[2] requires ({c}) {{ return *(char (*)[2])nullptr; }});\nstruct Ov : Lam {{ using Lam::operator(); char (&operator()(...) const)[1]; }} f;\n'+t,
     'ctor':f'struct R {{ R(auto u) requires ({c}); }};\nchar (&f(R))[2];\nchar (&f(...))[1];\n'+t,
     'written':f'template<class V> char (&f(V u))[2] requires ({c});\nchar (&f(...))[1];\n'+t,
     'concept':f'template<class V> concept Kc = {c};\ntemplate<class T> using A = int[Kc<T> ? 2 : 1];\n'}[h]

def compile_(b, f, level, flip):
    a = ['timeout', '60', b, '--target=x86_64-unknown-linux-gnu', '-std=c++20', f'-fclang-compat={level}', '-w', '-fsyntax-only']
    a += ['-DFLIP'] if flip else []
    p = subprocess.run(a + ['-fkiln-written-ref-keys', '-fkiln-dump-written-refs', f], capture_output=True, text=True)
    m = re.search(r'^keys +key=alias:A@.* rows=.* cert=(\d)$', p.stdout, re.M)
    q = subprocess.run(a + ['-DASK', f], capture_output=True, text=True)
    x = re.search(r"'(\d+) == 0'", q.stderr)
    return x and x[1], m and m[1], p.returncode

def one(j):
    name, decl, clause, arg, form = j
    f = os.path.join(OUT, re.sub('[^a-z0-9]+', '-', name.lower()).strip('-') + '-' + form + '.cpp')
    any_ = 'Any<@> && ' if os.environ.get('BESIDE') else ''
    with open(f, 'w') as o:
        o.write('template<class T> T &&DV() noexcept;\ntemplate<class T> concept Any = true;\n' + decl + '\n' + prog(form, any_ + clause)
                + f'A<{arg}> x;\n#ifdef ASK\nstatic_assert(sizeof(A<{arg}>) == 0);\n#endif\n')
    r = []
    for n, b in COMPILERS:
        v = []
        for level in ('22', '19'):
            x, y = compile_(b, f, level, 0), compile_(b, f, level, 1)
            k = 'ERR' if x[2] or y[2] or not x[0] or not y[0] else 'NOFLIP' if x[0] == y[0] else 'FALSE' if x[1] == y[1] == '1' else 'ok'
            v.append(f'{k} {x[1]}{y[1]}')
        r.append(f'{n}: ' + (v[0] if v[0] == v[1] else ' / '.join(v)))
    return f'{name:26} {form:8} ' + ' | '.join(r)

if len(sys.argv) < 3:
    sys.exit(__doc__)
OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)
COMPILERS = [x.split('=', 1) for x in sys.argv[2:]]
FORMS = os.environ.get('FORMS', 'auto,lambda,ctor,written,concept').split(',')
jobs = [(n, PRELUDE + d, c, 'int', h) for n, d, c in NAMED for h in FORMS] + [(*g, h) for g in GAPS for h in FORMS]
with concurrent.futures.ThreadPoolExecutor(int(os.environ.get('JOBS', '6'))) as e:
    for line in e.map(one, jobs):
        print(line, flush=True)
