//@ expect: compile-ok
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-var-init-closed-grammar-charge-cxx20.refs
// WP-4996: VarInit fails closed in C++20 for class-type non-type template
// parameter conversions (literal 0 for a dependent class-type NTTP with a
// constexpr converting constructor; class-type NTTP with constexpr operator
// bool used as a bool template argument).

template <class T, T v>
struct IC {
  static constexpr T value = v;
};

template <class T>
T &&declval() noexcept;

void probe_fn(int) noexcept;
void probe_fn(long);

template <bool B, class T = void>
struct EI {};
template <class T>
struct EI<true, T> {
  using type = T;
};

// 1. Literal 0 for a dependent parameter of type U with a constexpr converting ctor
template <class T, T v>
struct StructTarg {
  using type = int;
};
template <class T>
struct ConvNttp {
  constexpr ConvNttp(int) {
    if (!noexcept(probe_fn(declval<T>())))
      throw 0;
  }
};
template <class T>
struct HasNttpClass {
  template <class U>
  static char test(typename StructTarg<U, 0>::type *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<ConvNttp<T>>(0)) == 1;
};
template <class T>
struct UseNttpClass : IC<bool, HasNttpClass<T>::value> {};
static_assert(UseNttpClass<int>::value);
static_assert(!UseNttpClass<long>::value);

// 2. Class-type NTTP with constexpr conversion function used as a bool argument
template <class T>
struct BoolLit {
  constexpr BoolLit(int) {}
  constexpr operator bool() const { return noexcept(probe_fn(declval<T>())); }
};
template <class T, BoolLit<T> N>
struct HasNttpConv {
  template <class U>
  static char test(typename EI<N, U>::type *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<int>(0)) == 1;
};
template <class T>
struct UseNttpConv : IC<bool, HasNttpConv<T, 0>::value> {};
static_assert(UseNttpConv<int>::value);
static_assert(!UseNttpConv<long>::value);
