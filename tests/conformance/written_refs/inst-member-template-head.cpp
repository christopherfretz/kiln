// Per-specialization entries (spec/ast.md §18.9.2, §18.9.4, WP-3919):
// the template-head of a member template of a class template. The
// class's instantiation substitutes the member template's head with the
// outer arguments and rebuilds each name that depends on the member
// template's own parameters as a new dependent type, written where the
// pattern's was (§5.8); the member template specialization resolves it
// and records the row on the pattern's entry. A non-type parameter's
// type (a dependent name, `T::template Z<int>`) and a default type
// argument, in member function, class, alias and variable templates: a
// function template's rows are keyed by the specialization the deduction
// forms, the others' by the member template of the class
// specialization ([temp.mem]/1, [temp.param]/5, [temp.arg.general]/9).
// Member templates never used record nothing, and nothing is a miss.
// Two specializations of one member class template resolve its default
// argument differently: two rows under one key (`D1<int>::I`).
//@ written-refs: inst-member-template-head.refs
//@ std: c++20
struct Base { struct X { int m; }; template <class> struct Z { int m; }; };
namespace n { struct S : Base { struct X { int m; }; template <class> struct Z { int m; }; }; }
template <class P> struct M3 { template <class T, typename T::X *Q = nullptr> static int g(T) { return 0; } };
int u1 = M3<int>::g(n::S{});
template <class P> struct MDC { template <class T, class U = typename T::X> struct Inner { U u; }; };
MDC<int>::Inner<n::S> u6;
template <bool, class = void> struct EI {};
template <class U> struct EI<true, U> { using type = U; };
template <class P> struct M2 { template <class T, typename EI<(sizeof(typename T::X) > 0), int>::type = 0> static int g(T) { return 0; } };
int u9 = M2<int>::g(n::S{});
template <class P> struct F1 { template <class T, typename T::X *Q = nullptr> static int g(T) { return 0; } };
int f1 = F1<int>::g(n::S{});
template <class P> struct F2 { template <class T, typename T::template Z<int> *Q = nullptr> static int g(T) { return 0; } };
int f2 = F2<int>::g(n::S{});
template <class P> struct F3 { template <class T, class U = typename T::X> static int g(T) { return sizeof(U); } };
int f3 = F3<int>::g(n::S{});
template <class P> struct C1 { template <class T, typename T::X *Q = nullptr> struct I { int m; }; };
C1<int>::I<n::S> c1;
template <class P> struct C2 { template <class T, typename T::template Z<int> *Q = nullptr> struct I { int m; }; };
C2<int>::I<n::S> c2;
template <class P> struct C3 { template <class T, class U = typename T::X> struct I { U u; }; };
C3<int>::I<n::S> c3;
template <class P> struct A1 { template <class T, typename T::X *Q = nullptr> using I = T; };
A1<int>::I<n::S> a1;
template <class P> struct A2 { template <class T, typename T::template Z<int> *Q = nullptr> using I = T; };
A2<int>::I<n::S> a2;
template <class P> struct A3 { template <class T, class U = typename T::X> using I = U; };
A3<int>::I<n::S> a3;
template <class P> struct V1 { template <class T, typename T::X *Q = nullptr> static constexpr int v = 1; };
int v1 = V1<int>::v<n::S>;
template <class P> struct V2 { template <class T, typename T::template Z<int> *Q = nullptr> static constexpr int v = 2; };
int v2 = V2<int>::v<n::S>;
template <class P> struct V3 { template <class T, class U = typename T::X> static constexpr int v = sizeof(U); };
int v3 = V3<int>::v<n::S>;
template <class P> struct UN {
  template <class T, typename T::X *Q = nullptr> static int g(T) { return 0; }
  template <class T, class U = typename T::X> struct I { U u; };
  template <class T, typename T::template Z<int> *Q = nullptr> using A = T;
  template <class T, class U = typename T::X> static constexpr int v = 0;
};
UN<int> un;
template <class P> struct O { template <class R> struct M { template <class T, typename T::X *Q = nullptr, class U = typename T::X> static int g(T) { return 0; } }; };
int o = O<int>::M<long>::g(n::S{});
template <class P, class R> struct PS;
template <class P> struct PS<P, int> { template <class T, typename T::X *Q = nullptr, class U = typename T::X> static int g(T) { return 0; } };
int ps = PS<char, int>::g(n::S{});
namespace m { struct T { struct X { long b; }; }; }
template <class P> struct D1 { template <class U, class D = typename U::X> struct I { D d; }; };
D1<int>::I<n::S> d1a;
D1<int>::I<m::T> d1b;
