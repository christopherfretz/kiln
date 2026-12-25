// Dependent operands of `^^` in the written-reference table (WP-5560,
// spec/ast.md §18.4.1, §18.9.4): one dependent entry in the pattern and one
// for each specialization, as the control without `^^` on the line below
// has. A name the pattern resolves has one entry and none per
// specialization; a member of the current instantiation is
// `would-be-dep`.
//@ written-refs: reflect-operand-dependent.refs
//@ std: c++26
//@ args: -freflection
//@ skip(clang): clang does not implement P2996 reflection
using info = decltype(^^int);
struct B { int a; };
struct S { int a; static int s; int g(); struct M { }; enum { me }; ~S(); int operator()(int); };
struct D : B { static int s; int g(); struct M { }; enum { me }; int operator()(int); };
int f(); template <class T> int ft(); template <class T> struct CT { int a; };
namespace n { template <class T> int gt(); }
template <class T> constexpr int vt = 1;

template <class T> constexpr info r1 = ^^T::a;
template <class T> constexpr auto c1 = &T::a;
template <class T> constexpr info r2 = ^^T::s;
template <class T> constexpr auto c2 = &T::s;
template <class T> constexpr info r3 = ^^T::g;
template <class T> constexpr auto c3 = &T::g;
template <class T> constexpr info r4 = ^^T::me;
template <class T> constexpr int c4 = T::me;
template <class T> constexpr info r5 = ^^T::operator();
template <class T> constexpr auto c5 = &T::operator();
template <class T> constexpr info r6 = ^^typename T::M;
template <class T> constexpr int c6 = sizeof(typename T::M);
template <class T> constexpr info r7 = ^^T::~T;
template <class T> constexpr info r8 = ^^CT<T>::a;
template <class T> constexpr auto c8 = &CT<T>::a;
template <class T> constexpr info r9 = ^^ft<T>;
template <class T> constexpr auto c9 = &ft<T>;
template <class T> constexpr info s1 = ^^n::gt<T>;
template <class T> constexpr auto d1 = &n::gt<T>;
template <class T> constexpr info s2 = ^^vt<T>;
template <class T> constexpr int d2 = vt<T>;
template <class T> constexpr info s3 = ^^f;
template <class T> constexpr auto d3 = &f;
template <class T> constexpr info s4 = ^^n;
template <class T> constexpr info s5 = ^^S::a;

template <auto...> struct Values { };
Values<r1<S>, r2<S>, r3<S>, r4<S>, r5<S>, r6<S>, r7<S>, r8<S>, r9<S>, s1<S>, s2<S>, s3<S>, s4<S>, s5<S>> vs;
Values<r1<D>, r2<D>, r3<D>, r4<D>, r5<D>, r6<D>, r7<D>, r8<D>, r9<D>, s1<D>, s2<D>, s3<D>, s4<D>, s5<D>> vd;
Values<c1<S>, c2<S>, c3<S>, c4<S>, c5<S>, c6<S>, c8<S>, c9<S>, d1<S>, d2<S>, d3<S>> ws;
Values<c1<D>, c2<D>, c3<D>, c4<D>, c5<D>, c6<D>, c8<D>, c9<D>, d1<D>, d2<D>, d3<D>> wd;

// The current instantiation.
template <class T> struct X {
  int a; int g();
  struct I { static int k; };
  static consteval info x1() { return ^^a; }
  static consteval info x2() { return ^^X::a; }
  static consteval info x3() { return ^^X<T>::g; }
};
constexpr info x = X<int>::x1();

// Sites instantiated on their own: a default argument, an annotation, a
// dependent splice.
template <class T, info R = ^^T::a> struct Q { };
Q<S> q1;
template <class T> struct Y {
  [[=^^T::a]] int m;
};
Y<S> y1;
template <class T> int member(T o) { return o.[: ^^T::a :]; }
int z1 = member(S{}) + member(D{});
