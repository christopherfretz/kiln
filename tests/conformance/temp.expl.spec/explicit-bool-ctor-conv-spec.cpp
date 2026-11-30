// [temp.expl.spec], [dcl.fct.spec]/3 (WP-3794):
// an explicit specialization of a constructor template, member constructor
// template of a class template, or conversion function template keeps the
// template's value-dependent `explicit(bool)` specifier, evaluated for the
// specialization's arguments.
//@ expect: compile-ok
//@ std: c++20
namespace a {
struct X {};
struct Y { int a, b; };
}

// 1. Constructor template of a non-template class (true and false)
struct STrue {
  template <class U> constexpr explicit(sizeof(U) > 0) STrue(U) {}
};
template <> constexpr STrue::STrue(a::X) {}
static_assert(!__is_convertible(a::X, STrue));
STrue st_direct(a::X{});

struct SFalse {
  template <class U> constexpr explicit(sizeof(U) == 0) SFalse(U) {}
};
template <> constexpr SFalse::SFalse(a::X) {}
static_assert(__is_convertible(a::X, SFalse));
SFalse sf_copy = a::X{};
SFalse sf_direct(a::X{});

// 2. Member constructor template of a class template (true and false)
template <class T> struct M {
  template <class U> constexpr explicit(sizeof(U) > sizeof(T)) M(U) {}
};
template <> template <> constexpr M<char>::M(a::Y) {}
template <> template <> constexpr M<a::Y>::M(a::X) {}
static_assert(!__is_convertible(a::Y, M<char>));
static_assert(__is_convertible(a::X, M<a::Y>));
M<char> m_direct(a::Y{});
M<a::Y> m_copy = a::X{};
M<a::Y> m_direct2(a::X{});

// 3. Conversion function template (true and false)
struct EqTrue {
  constexpr bool operator==(EqTrue) const { return true; }
};
struct EqFalse {
  constexpr bool operator==(EqFalse) const { return false; }
};
struct Conv {
  template <class U> constexpr explicit(!(U{} == U{})) operator U() const { return {}; }
};
template <> constexpr Conv::operator EqTrue() const { return {}; }
template <> constexpr Conv::operator EqFalse() const { return {}; }
static_assert(__is_convertible(Conv, EqTrue));
static_assert(!__is_convertible(Conv, EqFalse));
EqTrue ct_copy = Conv{};
EqTrue ct_direct(Conv{});
EqFalse cf_direct(Conv{});

// 4. Member conversion function template of a class template (depends on both
// class and function template parameters)
template <class T> struct CV {
  template <class U> constexpr explicit(sizeof(U) > sizeof(T)) operator U() const { return {}; }
};
template <> template <> constexpr CV<char>::operator long() const { return 0; }
template <> template <> constexpr CV<long>::operator char() const { return 0; }
static_assert(!__is_convertible(CV<char>, long));
static_assert(__is_convertible(CV<long>, char));
long cv_direct(CV<char>{});
char cv_copy = CV<long>{};

// 5. In-class explicit specialization (CWG727) with no `explicit` of its own
struct InClass {
  template <class U> constexpr explicit(sizeof(U) > 1) InClass(U) {}
  template <> constexpr InClass(a::Y) {}
  template <> constexpr InClass(a::X) {}
};
static_assert(!__is_convertible(a::Y, InClass));
static_assert(__is_convertible(a::X, InClass));
InClass ic_direct(a::Y{});
InClass ic_copy = a::X{};
