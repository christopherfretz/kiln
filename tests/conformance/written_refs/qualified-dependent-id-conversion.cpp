// A constructor template's failed deduction during implicit conversion
// overload resolution, where the failure (calling a non-callable) sits in the
// template arguments of a qualified `lib::is_void<...>::value` inside
// `lib::enable_if_t<...>`, commits the same Failed Deduction key as the
// unqualified spelling (spec/ast.md §18.14.12, [temp.deduct.general]/8,
// [over.best.ics]/4, WP-4979).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: qualified-dependent-id-conversion.refs

namespace lib {
template <class T> T &&declval();
template <class T> struct is_void { static constexpr bool value = false; };
template <> struct is_void<void> { static constexpr bool value = true; };
template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <bool B, class T = void> using enable_if_t = typename enable_if<B, T>::type;

struct FU {
  template <class C> FU(C &&, enable_if_t<is_void<decltype(declval<C>()())>::value> * = nullptr) {}
};
struct FQ {
  template <class C>
  FQ(C &&, lib::enable_if_t<lib::is_void<decltype(lib::declval<C>()())>::value> * = nullptr) {}
};
} // namespace lib

struct S {
  S(const char *);
};
void raw_u(lib::FU);
void raw_u(S);
void raw_q(lib::FQ);
void raw_q(S);
void g() {
  raw_u("[]");
  raw_q("[]");
}
