// [dcl.type.class.deduct]/1, [temp.inst]/7 (WP-3861): a placeholder for a
// deduced class type as the declared type of a variable template (or of a
// static data member template) is deduced from the initializer of each
// specialization when the specialization is named, so its type is known
// to `decltype` and to member access before any other use.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags
template <class T> struct H2 {
  T t;
  constexpr H2(T x) : t(x) {}
};

// 1. The reported case and a constexpr one.
template <class T> inline H2 vt2 = T{};
static_assert(__is_same(decltype(vt2<int>), H2<int>));
template <class T> constexpr H2 vt = T{3};
static_assert(vt<long>.t == 3);
static_assert(__is_same(decltype(vt<long>), const H2<long>));

// 2. A partial specialization's placeholder, and a cv-qualified one.
template <class T> constexpr H2 vt<T *> = (long)sizeof(T);
static_assert(__is_same(decltype(vt<int *>), const H2<long>));
template <class T> inline const H2 cv = T{};
static_assert(__is_same(decltype(cv<char>), const H2<char>));

// 3. A static data member template.
struct S {
  template <class T> static inline H2 m = T{};
  template <class T> static constexpr H2 c = T{5};
};
static_assert(__is_same(decltype(S::m<int>), H2<int>));
static_assert(__is_same(decltype(S::c<short>), const H2<short>));
static_assert(S::c<short>.t == 5);

// 4. Named in a template.
template <class T> constexpr T use() { return vt<T>.t; }
static_assert(use<int>() == 3);
