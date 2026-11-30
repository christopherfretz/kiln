// [over.match.class.deduct]/1, /3, [dcl.fct.spec]/3 (WP-3794):
// a deduction guide synthesized from a constructor, constructor template,
// or user guide for an alias template preserves its value-dependent
// `explicit(bool)` specifier and evaluates it per specialization;
// `explicit(false)` after substitution is not explicit.
//@ expect: compile-ok
//@ std: c++20
template <class T, class U> inline constexpr bool is_same_v = false;
template <class T> inline constexpr bool is_same_v<T, T> = true;

// 1. Alias CTAD from a user guide with value-dependent explicit(bool) -> false
namespace alias_false {
template <class T> struct G {
  constexpr G(T) {}
  template <class U> constexpr G(U) {}
};
template <class U> explicit(sizeof(U) == 0) G(U) -> G<long>;
template <class T> using GA = G<T>;
GA g = 1.0;
static_assert(is_same_v<decltype(g), G<long>>);
GA gd(1.0);
static_assert(is_same_v<decltype(gd), G<long>>);
GA gl = {1.0};
static_assert(is_same_v<decltype(gl), G<long>>);
}

// 2. Alias CTAD from a user guide with value-dependent explicit(bool) -> true (direct-init)
namespace alias_true {
template <class T> struct G {
  constexpr G(T) {}
  template <class U> constexpr G(U) {}
};
template <class U> explicit(sizeof(U) > 0) G(U) -> G<long>;
template <class T> using GA = G<T>;
GA gd(1.0);
static_assert(is_same_v<decltype(gd), G<long>>);
}

// 3. Implicit guide from a constructor with value-dependent explicit(bool)
namespace implicit_ctor {
template <class T> struct H {
  constexpr explicit(sizeof(T) == 0) H(T) {}
};
H h = 1;
static_assert(is_same_v<decltype(h), H<int>>);
H hl = {1};
static_assert(is_same_v<decltype(hl), H<int>>);
H hd(1);
static_assert(is_same_v<decltype(hd), H<int>>);

template <class T> struct H2 {
  constexpr explicit(sizeof(T) > 0) H2(T) {}
};
H2 h2d(1);
static_assert(is_same_v<decltype(h2d), H2<int>>);
}

// 4. Implicit guide from a constructor template with value-dependent explicit(bool)
namespace implicit_ctor_tmpl {
template <class T> struct W { T t; };
template <class T> struct HP {
  HP(T);
  template <class... A> explicit(sizeof...(A) > 0) HP(W<T>, A...);
};
HP v = W<int>{};
static_assert(is_same_v<decltype(v), HP<int>>);

template <class T> struct HP2 {
  HP2(T);
  template <class... A> explicit(sizeof...(A) == 0) HP2(W<T>, A...);
};
HP2 v_direct(W<int>{});
static_assert(is_same_v<decltype(v_direct), HP2<int>>);
HP2 v_two = {W<int>{}, 1};
static_assert(is_same_v<decltype(v_two), HP2<int>>);
}

// 5. Implicit guide for a member class template whose explicit(bool) depends
// on both the enclosing class template parameter and the member's own parameter
namespace member_class_tmpl {
template <class T> struct O3 {
  template <class V> struct I {
    explicit(sizeof(T) > 1 && sizeof(V) > 0) I(V);
  };
};
O3<char>::I b = 1;
static_assert(is_same_v<decltype(b), O3<char>::I<int>>);
O3<int>::I bd(1);
static_assert(is_same_v<decltype(bd), O3<int>::I<int>>);
}
