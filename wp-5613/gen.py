import os
D='$B/wp-5613-probes/nb/'
PRE='''template <class T> T dv();
struct In { int c; int d[4]; };
struct S { int size; int a; In b[3]; using type = int; template <class U> struct M { using type = U; }; static int f(int); struct A { struct M { }; template <class X> struct N { }; }; int g(); };
struct No { };
#define offsetof(t, m) __builtin_offsetof(t, m)
template <class T, class F = void> struct W { static constexpr int v = 0; };
'''
def part(name, e, std='c++20', args=('S','int','No'), extra=''):
    s=PRE+extra+f'template <class T, class = void> struct P {{ static constexpr int v = 0; }};\ntemplate <class T> struct P<T, decltype((void)({e}))> {{ static constexpr int v = 1; }};\n'
    s+=f'template <class T, class = void> constexpr int V = 0;\ntemplate <class T> constexpr int V<T, decltype((void)({e}))> = 1;\n'
    # two equivalent-shaped partials, the second more constrained: ordering at the use
    s+=f'template <class T, class = void> struct Q {{ static constexpr int v = 0; }};\ntemplate <class T> struct Q<T, decltype((void)({e}))> {{ static constexpr int v = 1; }};\ntemplate <class T> struct Q<T *, decltype((void)({e}))> {{ static constexpr int v = 2; }};\n'
    s+='int main() { return 0'+''.join(f' + P<{a}>::v * 1 + V<{a}> * 10 + Q<{a}>::v * 100 + Q<{a} *>::v' for a in args)+'; }\n'
    open(D+name+'.'+std+'.cpp','w').write(s)
def raw(name, src, std='c++20'):
    open(D+name+'.'+std+'.cpp','w').write(PRE+src)
# lambdas
part('l01','[](auto *p) -> decltype(p->size) { return 0; }(dv<T *>())')
part('l02','[](auto *p) -> decltype((*p).size) { return 0; }(dv<T *>())')
part('l03','[](auto p) { return p.size; }(dv<T>())', args=('S',))
part('l04','[](auto p) -> decltype([](auto q) -> decltype(q.size) { return 0; }(p)) { return 0; }(dv<T>())')
part('l05','[](T *p) -> decltype(p->size) { return 0; }(dv<T *>())')
part('l06','[]<class U>(U *p) -> decltype(U::f(1)) { return 0; }(dv<T *>())')
part('l07','[]<class U = T>(int) -> typename U::type { return 0; }(1)')
part('l08','[](auto... p) -> decltype((p.size + ...)) { return 0; }(dv<T>(), dv<T>())')
part('l09','[](auto p) requires requires { p.size; } { return 0; }(dv<T>())')
part('l10','W<T, decltype([](auto p) -> decltype(p.size) { return 0; })>::v')
part('l11','[](auto *p) -> decltype(p->size) { struct L { int x; }; return L{1}.x; }(dv<T *>())')
part('l12','[](auto p) -> decltype(p.size) { return [](auto q) -> decltype(q.size) { return 0; }(p); }(dv<T>())')
raw('l20','''template <class T, class F = decltype([](auto *p) -> decltype(p->size) { return 0; }), class = decltype(F{}(dv<T *>()))> struct D { static constexpr int v = 1; };
template <class T> constexpr int t(D<T> *) { return 1; }
template <class T> constexpr int t(...) { return 0; }
int main() { return t<S>(nullptr) + t<int>(nullptr) + D<S>::v; }
''')
raw('l21','''template <class T, auto L = [](auto *p) -> decltype(p->size) { return 0; }, class = decltype(L(dv<T *>()))> constexpr int D = 1;
template <class T> constexpr int t(int, decltype(D<T>) * = nullptr) { return 1; }
template <class T> constexpr int t(...) { return 0; }
int main() { return t<S>(0) + t<int>(0) + D<S>; }
''')
raw('l22','''template <class F> struct E { };
template <> struct E<decltype([](auto *p) -> decltype(p->size) { return 0; })> { static constexpr auto f = [](auto *p) -> decltype(p->size) { return 0; }; };
template <class T> struct G { };
template <class T> struct G<E<decltype([](auto *p) -> decltype(p->size) { return 0; })> (T)> { template <class U> static auto h(U u) -> decltype([](auto *p) -> decltype(p->size) { return 0; }(u)); static int h(...); };
int main() { return sizeof(G<E<int>(int)>); }
''')
raw('l23','''template <class T, class = void> struct P { };
template <class T> struct P<T, decltype((void)[](auto *p) -> decltype(p->size) { return 0; }(dv<T *>()))> {
  template <class U, class = void> struct R { static constexpr int v = 0; };
  template <class U> struct R<U, decltype((void)[](auto *p) -> decltype(p->a) { return 0; }(dv<U *>()))> { static constexpr int v = 1; };
  static auto m() { return [](auto *p) -> decltype(p->size) { return 0; }; }
  static constexpr auto k = [](auto *p) -> decltype(p->size) { return 0; };
};
template <class F, class T, class = void> constexpr int can = 0;
template <class F, class T> constexpr int can<F, T, decltype((void)dv<F>()(dv<T *>()))> = 1;
int main() { return P<S>::R<S>::v + P<S>::R<int>::v + can<decltype(P<S>::m()), int> + can<decltype(P<S>::m()), S> + can<decltype(P<S>::k), No>; }
''')
raw('l24','''template <class T> concept C = requires(T t) { [](auto *p) -> decltype(p->size) { return 0; }(&t); };
template <class T> using Al = decltype([](auto *p) -> decltype(p->size) { return 0; }(dv<T *>()));
template <class T, class = void> struct P { static constexpr int v = 0; };
template <class T> struct P<T, W<Al<T>>> { static constexpr int v = 1; };
template <class T> requires C<T> struct P<T, void> { static constexpr int v = 2; };
int main() { return P<S>::v + P<S, W<int>>::v; }
''')
# offsetof
part('o01','__builtin_offsetof(T, a)', args=('S','int','No'))
part('o02','offsetof(T, a)')
part('o03','__builtin_offsetof(T, b[1].d[2])')
part('o04','offsetof(T, b[1].d[2])')
part('o05','__builtin_offsetof(T, b[sizeof(T)].c)')
part('o06','__builtin_offsetof(S, b[sizeof(T)].d[1])')
part('o07','__builtin_offsetof(typename T::A, m)')
part('o08','__builtin_offsetof(S, a) + sizeof(T)')
part('o09','__builtin_offsetof(T, a) + __builtin_offsetof(T, size)')
part('o10','new int[__builtin_offsetof(T, a) + 1]')
part('o11','(T{.size = 1, .a = 2})')
raw('o20','''template <class T, class = void> struct P { };
template <int N> struct Z { };
template <class T> struct P<T, Z<__builtin_offsetof(T, a)>> { template <class U, class = void> struct R; template <class U> struct R<U, Z<__builtin_offsetof(T, b[1].c) + __builtin_offsetof(U, a)>> { }; };
template <class T> struct Out { template <class U, class = void> struct R { }; int a; };
template <class T> template <class U> struct Out<T>::R<U, Z<__builtin_offsetof(Out<U>, a)>> { };
P<S, Z<4>> p; Out<int>::R<int, Z<0>> r;
int main() { }
''')
raw('o21','''template <class T, class U> struct P { };
template <int N> struct Z { };
template <class T> struct P<T, Z<__builtin_offsetof(T, nope)>> { };
P<S, Z<4>> p;
int main() { }
''')
# reflection
R='c++26'
part('r01','^^T::size',R); part('r02','^^typename T::type',R); part('r03','^^T::A::nope',R)
part('r04','^^T::template M<int>',R); part('r05','dv<T *>()->[:^^T::size:]',R); part('r06','dv<T>().[:^^T::size:]',R)
part('r07','(*dv<T *>()).[:^^S::size:]',R); part('r08','[:^^T::size:]',R); part('r09','&[:^^T::size:]',R)
part('r10','dv<typename [:^^T:]::type>()',R); part('r11','dv<typename [:^^typename T::type:]>()',R)
part('r12','^^T::f',R); part('r13','[:^^T::f:](1)',R); part('r14','^^T::~T',R); part('r15','^^T',R)
part('r16','requires { ^^T::size; }',R); part('r17','dv<[:^^T::type:]>()',R); part('r18','^^T::operator int',R)
part('r19','^^T::template f<int>',R); part('r20','dv<T *>()->template [:^^T::M:]<int>()',R)
part('r21','sizeof(^^T::size) + sizeof(^^T::a)',R); part('r22','[](auto *p) -> decltype(p->[:^^T::size:]) { return 0; }(dv<T *>())',R)
part('r23','[](auto *p) -> decltype(^^decltype(*p)::size) { return ^^int; }(dv<T *>())',R)
# other poison sites (a rejected match with no location)
part('x01','dv<T *>()->~T()'); part('x02','dv<T>().~decltype(dv<T>().size)()'); part('x03','dv<T *>()->S::~S()')
part('x04','dv<T>().T::size'); part('x05','dv<T>().template g<int>()'); part('x06','dv<T>().operator typename T::type()')
part('x07','W<T, typename T::template M<int>>::v'); part('x08','dv<typename T::template M<typename T::A>>()'); part('x09','T::operator typename T::type()')
part('x10','dv<T>().~T(), dv<T>().A::~A()')
