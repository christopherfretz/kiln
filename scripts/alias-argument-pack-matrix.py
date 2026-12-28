#!/usr/bin/env python3
"""Alias template arguments over an unexpanded pack, kiln against clang (WP-5845).

Each program has one operand form, as the argument of the alias `Ct<B, X, Y>`
(a `conditional_t`), in one place of a variadic template. A program is
compiled alone, linked and run; its answer is its exit code and its global
symbols. Three sets: `forms` (36 x 22), `types` (39 x 22: values that differ
per element, and a type trait below every form that is evaluated in a
pattern) and `named` (a function template-id over the pack, 1 x 22; WP-6028).

  alias-argument-pack-matrix.py --clang clang++-19 [--old OLD_KILN] [-j N] KILN

Compares KILN at `-fclang-compat=19` with clang 19 and, with --old, with
another kiln at 19 and 22, and prints one table per set and every row where
the two kilns or kiln and clang part. x86-64 only: the programs are run.
"""
import argparse
import concurrent.futures
import os
import re
import subprocess
import tempfile

PRELUDE = '''template <class...> using V = void;
template <class U, class...> using F = U;
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
template <class X, class Y> struct same_s { static constexpr bool value = false; }; template <class X> struct same_s<X, X> { static constexpr bool value = true; };
template <class X, class Y> constexpr bool same = same_s<X, Y>::value;
template <bool B> constexpr bool bv = B; template <bool B> struct bs { static constexpr bool value = B; };
template <class X> concept Vo = __is_same(X, void);
template <class T> T &&dv() noexcept; template <class...> constexpr int cnt1() { return 1; }
char gg(int); int gg(...);
struct Ba { int b; }; struct De : Ba {}; struct K { K(int); };
struct A { int x; }; struct A2 { int x; }; struct N {};
int ov(long) { return 1; } int ov(char) { return 2; }
template <class...> struct L {}; int lv(L<>) { return 0; } template <class... R> int lv(L<long, R...>) { return 1 + 3 * lv(L<R...>{}); } template <class... R> int lv(L<char, R...>) { return 2 + 3 * lv(L<R...>{}); }
template <class T> struct Hold { T v; Hold(int i) : v(i) {} };
template <class T> using Id = T; template <class... T> using Lt = L<T...>;
'''
D='decltype(T::x)'
FORMS = {
'tr-is_same':f'__is_same(V<{D}>, void)','tr-not-is_same':f'!__is_same(V<{D}>, int)','tr-is_void':f'__is_void(V<{D}>)','tr-base_of':f'__is_base_of(Ba, F<De, {D}>)',
'tr-convertible':f'__is_convertible(F<int, {D}>, long)','tr-constructible':f'__is_constructible(K, F<int, {D}>)','tr-trivial':f'__is_trivially_copyable(F<int, {D}>)',
'tr-same-both':f'__is_same(T, T) && __is_void(V<{D}>)','array_rank':f'__array_rank(F<int[2], {D}>) == 1','array_extent':f'__array_extent(F<int[2], {D}>, 0) == 2',
'rvalue_expr':f'__is_rvalue_expr((F<int, {D}>)0)','sizeof':f'sizeof(V<{D}> *) != 0','alignof':f'alignof(F<int, {D}>) == 4','noexcept':f'noexcept((F<int, {D}>)0)',
'noexcept-dv':f'noexcept(dv<F<int, {D}>>())','requires':f'requires {{ typename V<{D}>; }}','concept':f'Vo<V<{D}>>','var-tmpl':f'same<V<{D}>, void>',
'static-mem':f'same_s<V<{D}>, void>::value','var-of-trait':f'bv<__is_same(V<{D}>, void)>','mem-of-trait':f'bs<__is_same(V<{D}>, void)>::value','sizeofpack':'sizeof...(T) != 0',
'cast':f'(F<bool, {D}>)true','static_cast':f'static_cast<F<bool, {D}>>(1)','braced':f'F<bool, {D}>{{true}}','cond':f'__is_same(V<{D}>, void) ? true : false',
'alias-of-trait':f'sizeof(Ct<__is_same(V<{D}>, void), long, char>) == 8','class-of-trait':f'sizeof(typename C<__is_same(V<{D}>, void), long, char>::type) == 8',
'call':f'sizeof(gg((F<int, {D}>)0)) == 1','offsetof':f'__builtin_offsetof(F<Ba, {D}>, b) == 0','types_compat':f'__builtin_types_compatible_p(V<{D}>, void)',
'choose':f'__builtin_choose_expr(__is_same(V<{D}>, void), 1, 0) == 1','lambda':f'[] {{ return __is_same(V<{D}>, void); }}()','valdep':f'__is_same(V<{D}>, void) && sizeof(T) > 0',
'constant_p':f'__builtin_constant_p((F<int, {D}>)0)','reflect-size':f'sizeof(F<char[8], {D}>) == 8',
}
SIZE = f'sizeof(V<{D}> *) != 0'
TRAIT = f'__is_same(V<{D}>, void)'
FORMS2 = {
# every listed form with a value every element has
'k-sizeof-expr':f'sizeof((F<int, {D}>)0) == 4','k-char':f"{SIZE} && 'a'",'k-fcast':f'bool({SIZE})','k-uminus':f'-(F<int, {D}>)1 < 0','k-not':f'!(sizeof(V<{D}> *) == 0)','k-cond':f'sizeof(V<{D}> *) != 0 ? true : false','k-paren':f'(({SIZE}))','k-arith':f'sizeof(V<{D}> *) + 1 > sizeof(V<{D}> *)','k-noexcept-op':f'noexcept((F<int, {D}>)0 + 1)',
# a value that differs per element: A gives true, A2 false
'e-sizeof':f'sizeof(F<T, {D}>) == 4','e-alignof':f'alignof(F<T, {D}>) == 4','e-noexcept':f'noexcept(F<T, {D}>())','e-ccast':f'(F<bool, {D}>)(sizeof(T) == 4)','e-scast':f'static_cast<F<bool, {D}>>(sizeof(T) == 4)','e-fcast':f'bool(sizeof(F<T, {D}>) == 4)','e-not':f'!(sizeof(F<T, {D}>) == 16)','e-cond':f'sizeof(F<T, {D}>) == 4 ? true : false','e-sizeof-expr':f'sizeof(dv<F<T, {D}>>()) == 4','e-mix':f'{SIZE} && sizeof(T) == 4','e-trait':f'__is_same(F<T, {D}>, A)',
# a trait below a listed form: must stay dependent
'x-and':f'{SIZE} && {TRAIT}','x-or':f'sizeof(V<{D}> *) == 0 || {TRAIT}','x-cond':f'{TRAIT} ? {SIZE} : false','x-cond2':f'{SIZE} ? {TRAIT} : false','x-not':f'!(!{TRAIT})','x-ccast':f'(F<bool, {D}>){TRAIT}','x-scast':f'static_cast<bool>({TRAIT})','x-fcast':f'bool({TRAIT})','x-eq':f'{TRAIT} == ({SIZE})','x-paren':f'(({TRAIT}))',
'x-noexcept':f'noexcept(nx<{TRAIT}>())','x-sizeof-fn':f'sizeof(fb<{TRAIT}>(0)) == 8','x-sizeof-arr':f'sizeof(char[{TRAIT} + 1]) == 2','x-sizeof-arr2':f'sizeof(F<char[{TRAIT} + 1], {D}>) == 2','x-sizeof-ty':f'sizeof(F<Ct<{TRAIT}, long, char>, {D}>) == 8','x-alignof-ty':f'alignof(typename C<{TRAIT}, long, char>::type) == 8','x-sizeof-cond':f'sizeof({TRAIT} ? 1 : 2) == 4','x-sizeof-cls':f'sizeof(Hold<Ct<{TRAIT}, long, char>>) == 8','x-sizeof-cls2':f'sizeof(Hold<char[{TRAIT} + 1]> *) == 8',
}
FORMS3 = {'named-function': f'{SIZE} && tid<{TRAIT}>()'}
PRELUDE2 = PRELUDE.replace('struct A2 { int x; };', 'struct A2 { int x; double y; A2() noexcept(false); };') + \
    'template <bool B> int nx() noexcept(B); template <bool B> Ct<B, long, char> fb(int);\n' \
    'template <bool N> constexpr bool tid() { return N; }\n'
ALIAS = 'Ct<(ARG), long, char>'
PLACES = {
'param':('template <class... T> int f(@... v) { return (ov(v) + ...); }','f<A>(1)'),
'param2':('template <class... T> int f(@... v) { return (ov(v) + ...); }','f<A, A2>(1, 1)'),
'param-sfinae':('template <class... T> int f(@... v) { return (ov(v) + ...); } template <class...> int f(...) { return 9; }','f<A>(1) * 10 + f<N>(1)'),
'targ-body':('template <class... T> int f() { return lv(L<@...>{}); }','f<A, A2>()'),
'targ-sig':('template <class... T> int f(L<@...> v) { return lv(v); }','f<A>({})'),
'targ-ret':('template <class... T> L<@...> f() { return {}; }','lv(f<A>())'),
'base':('template <class... T> struct S : Hold<@>... { S() : Hold<@>(1)... {} int g() { return (ov(Hold<@>::v) + ...); } };','S<A>().g() * 10 + (sizeof(S<A>) == 8)'),
'fold':('template <class... T> int f() { return (ov(@(1)) + ...); }','f<A, A2>()'),
'nested':('template <class... T> int f() { return (lv(L<@, long>{}) + ...); }','f<A, A2>()'),
'nested-pack':('template <class... T> struct O { template <class... U> static int g(L<Ct<(ARG), U, char>...>) { return lv(L<Ct<(ARG), U, char>...>{}); } };','O<A>::g<long>({})'),
'capture':('template <class... T> int f() { return [...v = @(1)] { return (ov(v) + ...); }(); }','f<A, A2>()'),
'lambda-in-fold':('template <class... T> int f() { return ([] { @ v = 1; return ov(v); }() + ...); }','f<A, A2>()'),
'lambda-const':('template <class... T> int f() { return ([] { constexpr bool b = (ARG); Ct<b, long, char> v = 1; return ov(v); }() + ...); }','f<A, A2>()'),
'in-alias':('template <class... T> int f(Id<@>... v) { return (ov(v) + ...); }','f<A>(1)'),
'alias-pack':('template <class... T> int f(Lt<@...> v) { return lv(v); }','f<A>({})'),
'type-dep':('template <class... T> int f(Ct<(ARG), T *, char>... v) { return (sizeof(v) + ...); }','f<A, A2>(nullptr, nullptr)'),
'init-list':('template <class... T> int f() { int a[] = {ov(@(1))...}; return a[0] * 10 + sizeof(a) / 4; }','f<A, A2>()'),
'partial-spec':('template <class, class> struct P { static constexpr int v = 1; }; template <class... T> struct P<L<T...>, L<@...>> { static constexpr int v = 2; };','P<L<A, A2>, L<long, long>>::v * 10 + P<L<N>, L<long>>::v'),
'after-false':('template <class... T> int f(@... v) { return (ov(v) + ...); }','ov(Ct<false, long, char>(1)) * 10 + ov(Ct<true, long, char>(1))'),
'class-form':('template <class... T> int f(typename C<(ARG), long, char>::type... v) { return (ov(v) + ...); }','f<A>(1)'),
'pack-param-alias':('template <bool... B> struct Bs { static constexpr int n = (0 + ... + B); }; template <bool... B> using Bt = Bs<B...>; template <class... T> int f() { return Bt<(ARG)...>::n; }','f<A, A2>()'),
'default-arg':('template <class... T> int f(@... v) { return (ov(v) + ...); } template <class... T> int h(int i = (ov(@(1)) + ...)) { return i; }','h<A, A2>()'),
}


def answer(source, command, work):
    """(exit code or 'crash' / 'rejected', symbols) of one program."""
    asm = work + '.s'
    run = subprocess.run(command + ['-w', '-std=c++20', '-S', source, '-o', asm], capture_output=True, text=True)
    if run.returncode:
        return ('crash' if run.returncode != 1 or 'internal' in run.stderr else 'rejected'), ()
    with open(asm) as f:
        symbols = sorted(set(re.findall(r'^\s*\.(?:globl|weak)\s+(\S+)', f.read(), re.M)))
    subprocess.run(['cc', '-Wa,--no-warn', '-no-pie', asm, '-o', work], check=True)
    return subprocess.run([work]).returncode, tuple(symbols)


def ran(a):
    return isinstance(a[0], int)


def table(name, rows, key):
    right = [r for r in rows.values() if ran(r[key]) and r[key][0] == r['clang'][0]]
    both = [r for r in right if r[key] == r['clang']]
    count = lambda f: sum(1 for r in rows.values() if f(r[key], r['clang']))
    print(f'  {name:<10} right value {len(right)}, value and symbols {len(both)};',
          'both reject', count(lambda k, c: not ran(k) and not ran(c)), '| other value',
          count(lambda k, c: ran(k) and ran(c) and k[0] != c[0]), '| only clang rejects',
          count(lambda k, c: ran(k) and not ran(c)), '| only kiln rejects or crashes',
          count(lambda k, c: not ran(k) and ran(c)))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument('kiln')
    p.add_argument('--clang', default='clang++-19')
    p.add_argument('--old')
    p.add_argument('-j', type=int, default=4)
    a = p.parse_args()
    compilers = {'clang': [a.clang, '-fno-addrsig'], 'new': [a.kiln, '-fclang-compat=19']}
    if a.old:
        compilers |= {'new 22': [a.kiln, '-fclang-compat=22'], 'old': [a.old, '-fclang-compat=19'],
                      'old 22': [a.old, '-fclang-compat=22']}
    with tempfile.TemporaryDirectory() as tmp, concurrent.futures.ThreadPoolExecutor(a.j) as pool:
        for name, forms, prelude in (('forms', FORMS, PRELUDE), ('types', FORMS2, PRELUDE2), ('named', FORMS3, PRELUDE2)):
            jobs = {}
            for form, text in forms.items():
                for place, (body, call) in PLACES.items():
                    row = f'{form} / {place}'
                    base = os.path.join(tmp, f'{name}-{form}-{place}')
                    with open(base + '.cpp', 'w') as f:
                        f.write(prelude + body.replace('@', ALIAS).replace('ARG', text) + f'\nint main() {{ return {call}; }}\n')
                    for i, (c, command) in enumerate(compilers.items()):
                        jobs[row, c] = pool.submit(answer, base + '.cpp', command, f'{base}-{i}')
            rows = {}
            for (row, c), job in jobs.items():
                rows.setdefault(row, {})[c] = job.result()
            print(f'{name}: {len(rows)} programs, clang rejects', sum(not ran(r['clang']) for r in rows.values()))
            for c in ('old', 'new') if a.old else ('new',):
                table(c, rows, c)
            if not a.old:
                for row, r in rows.items():
                    if r['new'][0] != r['clang'][0]:
                        print(f'    {row}: kiln', r['new'][0], 'clang', r['clang'][0])
                continue
            lists = {
                'worse than old in value': lambda r: ran(r['old']) and r['old'][0] == r['clang'][0] != r['new'][0],
                'worse than old, symbols only': lambda r: ran(r['old']) and r['old'] == r['clang'] != r['new'] and r['new'][0] == r['clang'][0],
                'old gives a value, new none': lambda r: ran(r['old']) and not ran(r['new']),
                'old gives no value, new another than clang': lambda r: not ran(r['old']) and ran(r['new']) and r['new'][0] != r['clang'][0],
                'level 22 differs': lambda r: r['old 22'] != r['new 22'],
            }
            for title, test in lists.items():
                hits = [row for row in rows if test(rows[row])]
                print(f'  {title}: {len(hits)}')
                for row in hits:
                    print(f'    {row}:', ', '.join(f'{c} {rows[row][c][0]}' for c in ('old', 'old 22', 'new', 'clang')))


if __name__ == '__main__':
    main()
