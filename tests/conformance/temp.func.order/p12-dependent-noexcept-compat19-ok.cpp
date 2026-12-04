// WP-4380: under clang 19, partial ordering of dependent function prototypes
// ignores non-deduced exception-specification mismatches (fixed in clang 22;
// see p12-dependent-noexcept-compat22-ambiguous.cpp).
//@ requires: clang<22
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags

struct TTrue { static constexpr bool v = true; };
template <class T> struct Box {
  static constexpr bool v = true;
  static constexpr bool w = true;
};

void g_ip(int *) noexcept;
void g_tp(TTrue *) noexcept;
void g_tt(TTrue) noexcept;
void g_box(Box<int>) noexcept;

template <class T> int r1(void (&)(T));
template <class T> long r1(void (&)(T *) noexcept);

template <class T> int r2(void (&)(T));
template <class T> long r2(void (&)(T *) noexcept(T::v));

template <class T = int> int r3(void (&)(TTrue));
template <class T> long r3(void (&)(T) noexcept(T::v));

template <class T> int r4(void (&)(T) noexcept(T::v));
template <class T> long r4(void (&)(Box<T>) noexcept(Box<T>::w));

void use() {
  static_assert(sizeof(r1(g_ip)) == sizeof(long));
  static_assert(sizeof(r2(g_tp)) == sizeof(long));
  static_assert(sizeof(r3(g_tt)) == sizeof(int));
  static_assert(sizeof(r4(g_box)) == sizeof(long));
}
