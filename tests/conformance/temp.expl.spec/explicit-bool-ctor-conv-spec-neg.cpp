// [temp.expl.spec], [dcl.fct.spec]/3 (WP-3794):
// copy-initialization is rejected when an explicit specialization of a
// constructor template, member constructor template of a class template, or
// conversion function template inherits a value-dependent `explicit(bool)`
// that evaluates to true.
//@ expect: compile-fail
//@ std: c++20
//@ diag: 22:7 error "no viable conversion from 'a::X' to 'STrue'"
//@ diag: 28:9 error "no viable conversion from 'a::Y' to 'M<char>'"
//@ diag: 37:9 error "no viable conversion from 'Conv' to 'EqFalse'"
//@ diag: 43:6 error "no viable conversion from 'CV<char>' to 'long'"
//@ diag: 49:9 error "no viable conversion from 'a::Y' to 'InClass'"
namespace a {
struct X {};
struct Y { int a, b; };
}

struct STrue {
  template <class U> constexpr explicit(sizeof(U) > 0) STrue(U) {}
};
template <> constexpr STrue::STrue(a::X) {}
STrue st_copy = a::X{};

template <class T> struct M {
  template <class U> constexpr explicit(sizeof(U) > sizeof(T)) M(U) {}
};
template <> template <> constexpr M<char>::M(a::Y) {}
M<char> m_copy = a::Y{};

struct EqFalse {
  constexpr bool operator==(EqFalse) const { return false; }
};
struct Conv {
  template <class U> constexpr explicit(!(U{} == U{})) operator U() const { return {}; }
};
template <> constexpr Conv::operator EqFalse() const { return {}; }
EqFalse cf_copy = Conv{};

template <class T> struct CV {
  template <class U> constexpr explicit(sizeof(U) > sizeof(T)) operator U() const { return {}; }
};
template <> template <> constexpr CV<char>::operator long() const { return 0; }
long cv_copy = CV<char>{};

struct InClass {
  template <class U> constexpr explicit(sizeof(U) > 1) InClass(U) {}
  template <> constexpr InClass(a::Y) {}
};
InClass ic_copy = a::Y{};
