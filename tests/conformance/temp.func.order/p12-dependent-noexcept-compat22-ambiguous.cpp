// WP-4380: under clang 22, partial ordering of dependent function prototypes
// rejects non-deduced exception-specification mismatches (unlike clang 19; see
// p12-dependent-noexcept-compat19-ok.cpp).
//@ requires: clang>=22
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 45:9 error "call to 'r1' is ambiguous"
//@ diag: 32:24 note "candidate function [with T = int *]"
//@ diag: 33:25 note "candidate function [with T = int]"
//@ diag: 46:9 error "call to 'r2' is ambiguous"
//@ diag: 35:24 note "candidate function [with T = TTrue *]"
//@ diag: 36:25 note "candidate function [with T = TTrue]"
//@ diag: 47:9 error "call to 'r3' is ambiguous"
//@ diag: 38:30 note "candidate function [with T = int]"
//@ diag: 39:25 note "candidate function [with T = TTrue]"
//@ diag: 48:9 error "call to 'r4' is ambiguous"
//@ diag: 41:24 note "candidate function [with T = Box<int>]"
//@ diag: 42:25 note "candidate function [with T = int]"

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
  (void)r1(g_ip);
  (void)r2(g_tp);
  (void)r3(g_tt);
  (void)r4(g_box);
}
