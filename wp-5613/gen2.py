exec(open('gen.py').read().split('# lambdas')[0].replace("/nb/","/nb2/"))
def targ(name, a, std='c++20', extra='', args=('S','int','No','Two')):
    X='''template <template <class> class A, template <class> class B = A> struct Z2 { using type = void; };
template <template <class...> class A> using ZA = void;
struct Two { template <class X> struct N { using type = X; }; template <class X> using M = X; struct A { int m; }; int size, a; };
template <class...> using vt = void;
'''+extra
    s=PRE+X+f'template <class T, class = void> struct P {{ static constexpr int v = 0; }};\ntemplate <class T> struct P<T, {a}> {{ static constexpr int v = 1; }};\n'
    s+=f'template <class T, class = void> constexpr int V = 0;\ntemplate <class T> constexpr int V<T, {a}> = 1;\n'
    s+='int main() { return 0'+''.join(f' + P<{x}>::v + V<{x}>' for x in args)+'; }\n'
    open(D+name+'.'+std+'.cpp','w').write(s)
targ('t01','typename Z2<T::template N>::type'); targ('t02','typename Z2<T::template N, T::template N>::type'); targ('t03','ZA<T::template M>')
targ('t04','vt<typename T::template N<int>, typename T::template N<int>>'); targ('t05','decltype((void)dv<T>().T::template N<int>::x)')
targ('t06','decltype((void)Z2<T::template N>())'); targ('t07','vt<decltype(dv<T>().T::A::m), decltype(dv<T>().T::A::m)>')
targ('t08','decltype((void)dv<T>().operator typename T::A())'); targ('t09','decltype((void)dv<T>().T::operator int())')
targ('t10','vt<typename Z2<T::template N>::type, typename Z2<T::template N>::type>')
targ('t11','decltype((void)([]<template <class> class Q>(Q<int> *) -> typename Q<int>::type * { return 0; }.template operator()<T::template N>(nullptr)))')
targ('t12','decltype((void)dv<T>().T::A::~A())'); targ('t13','decltype((void)dv<T *>()->T::nope::~nope())')
targ('t14','NAMED(T)',extra='#define NAMED(t) vt<typename t::template N<int>, decltype(__builtin_offsetof(t, a)), typename Z2<t::template N>::type>\n')
targ('t15','decltype((void)^^T::template N)','c++26'); targ('t16','vt<typename [:^^T::template N:]<int>>','c++26')
targ('t17','vt<decltype(^^T::size), decltype(^^T::size)>','c++26'); targ('t18','decltype((void)(^^T::size == ^^S::size, ^^T::A::m))','c++26')
targ('t19','NM(T)','c++26',extra='#define NM(t) decltype((void)^^t::size)\n'); targ('t20','decltype((void)(^^T::size, ^^T::nope, ^^T::size))','c++26')
targ('t21','decltype((void)([](auto p) { return ^^decltype(p)::size; }(dv<T>())))','c++26')
