//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-var-init-and-constexpr-body-charge-r1-body.refs
// WP-4996: VarInit and ConstexprBody fail closed for every R1 sizeof-probe
// rejection and ConstexprBody body-shape rejection.

template <class T, T v>
struct IC {
  static constexpr T value = v;
};

template <bool B, class T = void>
struct EI {};
template <class T>
struct EI<true, T> {
  using type = T;
};

template <class T, T>
struct SameType;

template <class T>
T &&declval() noexcept;

void probe(int) noexcept;
void probe(long);

template <class T>
struct W {
  W() noexcept(noexcept(probe(declval<T>())));
};

template <class U>
struct Wrap {
  U x;
};

template <bool B>
struct TagBool {};

// 1. Candidate param EI<noexcept(W<U>())> *
template <class T>
struct r1_noexcept_param {
  template <class U>
  static char test(EI<noexcept(W<U>())> *);
  template <class U>
  static double test(...);
  static bool const value = (sizeof(test<T>(nullptr)) == 1);
};
template <class T>
struct u_noexcept_param : IC<bool, r1_noexcept_param<T>::value> {};
static_assert(u_noexcept_param<int>::value);

// 2. Candidate return type char (&)[1 + noexcept(W<U>())]
template <class T>
struct r1_ret_array {
  template <class U>
  static char (&test(int))[1 + noexcept(W<U>())];
  template <class U>
  static double test(...);
  static bool const value = (sizeof(test<T>(0)) == 2);
};
template <class T>
struct u_ret_array : IC<bool, r1_ret_array<T>::value> {};
static_assert(u_ret_array<int>::value);

// 3. Candidate with default template arg (class = typename EI<...>::type)
template <class T>
struct r1_default_targ {
  template <class U, class = typename EI<noexcept(W<U>())>::type>
  static char test(int);
  template <class U>
  static double test(...);
  static bool const value = (sizeof(test<T>(0)) == 1);
};
template <class T>
struct u_default_targ : IC<bool, r1_default_targ<T>::value> {};
static_assert(u_default_targ<int>::value);

// 4. Candidate taking Wrap<U> by value
template <class T>
struct r1_by_value {
  template <class U>
  static char test(Wrap<U>);
  template <class U>
  static double test(...);
  static bool const value = (sizeof(test<T>(0)) == 1);
};
template <class T>
struct u_by_value : IC<bool, r1_by_value<T>::value> {};
static_assert(!u_by_value<int>::value);

// 5. Candidate brought by using-declaration
struct BaseProbe {
  template <class U>
  static char test(int *);
};
template <class T>
struct r1_using_decl : BaseProbe {
  using BaseProbe::test;
  template <class U>
  static double test(...);
  static bool const value = (sizeof(test<T>(nullptr)) == 1);
};
template <class T>
struct u_using_decl : IC<bool, r1_using_decl<T>::value> {};
static_assert(u_using_decl<int>::value);

// 6. Explicit template argument TagBool<noexcept(W<T>())>
template <class T>
struct r1_explicit_arg {
  template <class U>
  static char test(U *);
  template <class U>
  static double test(...);
  static bool const value = (sizeof(test<TagBool<noexcept(W<T>())>>(nullptr)) == 1);
};
template <class T>
struct u_explicit_arg : IC<bool, r1_explicit_arg<T>::value> {};
static_assert(u_explicit_arg<int>::value);

// 7. Callee qualified by another class Q<T>::test<T>(nullptr)
template <class T>
struct OtherHost {
  template <class U>
  static char test(U *);
  template <class U>
  static double test(...);
};
template <class T>
struct r1_other_class {
  static bool const value =
      (sizeof(OtherHost<T>::template test<T>(nullptr)) == 1);
};
template <class T>
struct u_other_class : IC<bool, r1_other_class<T>::value> {};
static_assert(u_other_class<int>::value);

// 8. Non-literal call argument declval<T>()
template <class T>
struct r1_declval_arg {
  template <class U>
  static char test(int);
  template <class U>
  static double test(...);
  static bool const value = (sizeof(test<T>(declval<T>())) == 1);
};
template <class T>
struct u_declval_arg : IC<bool, r1_declval_arg<T>::value> {};
static_assert(u_declval_arg<int>::value);

// 9. SameType<void (*)() noexcept, &U::f> where U::f has dependent exc spec
//    (both selected true and failed-deduction false must charge: R1.6)
template <class T>
struct DepStaticFn {
  static void f() noexcept(sizeof(T) == sizeof(int));
};
template <class T>
struct r1_dep_exc_addr {
  template <class U>
  static char test(SameType<void (*)() noexcept, &U::f> *);
  template <class U>
  static double test(...);
  static bool const value = (sizeof(test<DepStaticFn<T>>(0)) == 1);
};
template <class T>
struct u_dep_exc_addr : IC<bool, r1_dep_exc_addr<T>::value> {};
static_assert(u_dep_exc_addr<int>::value);
static_assert(!u_dep_exc_addr<char>::value);

// 10. decltype(probe(declval<U>())) * candidate shape
template <class T>
struct r1_decltype_probe {
  template <class U>
  static char test(decltype(probe(declval<U>()), 0) *);
  template <class U>
  static double test(...);
  static bool const value = (sizeof(test<T>(nullptr)) == 1);
};
template <class T>
struct u_decltype_probe : IC<bool, r1_decltype_probe<T>::value> {};
static_assert(u_decltype_probe<int>::value);

// 11. Constexpr body with two statements
struct PlainNt {
  void operator()(int) const noexcept;
};
template <class Fn>
constexpr bool ce_two_stmts() {
  int x = 0;
  return noexcept(declval<Fn>()(x));
}
template <class Fn>
struct u_two_stmts : IC<bool, ce_two_stmts<Fn>()> {};
static_assert(u_two_stmts<PlainNt>::value);

// 12. Constexpr body returning a parameter
template <class T>
constexpr bool ce_ret_param(T p) {
  return p;
}
template <class T>
struct u_ret_param : IC<bool, ce_ret_param<T>(true)> {};
static_assert(u_ret_param<bool>::value);
