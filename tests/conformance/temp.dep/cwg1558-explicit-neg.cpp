// CWG 1558: `Nope` twins for instantiation-dependent `explicit(sizeof(I *) > 0)`
// and `explicit(sizeof(I *) == 0)` on constructor templates, conversion
// function templates, class template constructors, and deduction guides.
//@ expect: compile-fail
//@ oracle: gcc
//@ args: -std=c++23
//@ diag: 21 error "no matching constructor for initialization of 'W1'"
//@ diag: 24 error "no viable conversion from 'n::S' to 'W2'"
//@ diag: 27 error "no matching conversion for static_cast from 'W3' to 'n::S'"
//@ diag: 29 error "no type named 'Nope' in 'n::S'"
//@ diag: 30 error "no viable conversion from 'int' to 'W4<n::S>'"
//@ diag: 34 error "no viable constructor or deduction guide for deduction of template arguments of 'G1'"
//@ diag: 38 error "no viable constructor or deduction guide for deduction of template arguments of 'G2'"

struct Base { struct X { int m; }; };
namespace n { struct S : Base { struct X { int m; }; }; }
template <class...> using void_t = void;
#define I void_t<typename T::Nope>

struct W1 { template <class T> explicit(sizeof(I *) > 0) W1(T) {} };
W1 w1{n::S{}};

struct W2 { template <class T> explicit(sizeof(I *) == 0) W2(T) {} };
W2 w2 = n::S{};

struct W3 { template <class T> explicit(sizeof(I *) > 0) operator T() { return {}; } };
n::S u3 = static_cast<n::S>(W3{});

template <class T> struct W4 { explicit(sizeof(I *) == 0) W4(int) {} };
W4<n::S> w4 = 0;

template <class T> struct G1 { G1(n::S) {} };
template <class T> explicit(sizeof(I *) > 0) G1(T) -> G1<int>;
G1 g1{n::S{}};

template <class T> struct G2 { G2(n::S) {} };
template <class T> explicit(sizeof(I *) == 0) G2(T) -> G2<int>;
G2 g2 = n::S{};
