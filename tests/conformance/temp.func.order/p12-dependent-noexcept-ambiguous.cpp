// WP-4380: [temp.deduct.partial]/12, [temp.func.order]: template parameters
// named in a dependent `noexcept(...)` of a function type are used in the
// compared parameter type and cannot remain undeduced during partial ordering.
// When both candidates have indistinguishable conversions, the call is
// ambiguous across function-reference, function-pointer, member-function-
// pointer, and decayed function-parameter forms (C++17+).
//@ expect: compile-fail
//@ std: c++17
//@ strict-diags
//@ diag: 77:9 error "call to 'r_ref' is ambiguous"
//@ diag: 52:24 note "candidate function [with T = TTrue]"
//@ diag: 53:25 note "candidate function [with T = TTrue]"
//@ diag: 78:9 error "call to 'r_ref' is ambiguous"
//@ diag: 52:24 note "candidate function [with T = TFalse]"
//@ diag: 53:25 note "candidate function [with T = TFalse]"
//@ diag: 79:9 error "call to 'r_ref_nx' is ambiguous"
//@ diag: 55:24 note "candidate function [with T = TTrue]"
//@ diag: 56:25 note "candidate function [with T = TTrue]"
//@ diag: 80:9 error "call to 'r_ptr' is ambiguous"
//@ diag: 58:24 note "candidate function [with T = TFalse]"
//@ diag: 59:25 note "candidate function [with T = TFalse]"
//@ diag: 81:9 error "call to 'r_ptr' is ambiguous"
//@ diag: 58:24 note "candidate function [with T = TFalse]"
//@ diag: 59:25 note "candidate function [with T = TFalse]"
//@ diag: 82:9 error "call to 'r_ptr_nx' is ambiguous"
//@ diag: 61:24 note "candidate function [with T = TTrue]"
//@ diag: 62:25 note "candidate function [with T = TTrue]"
//@ diag: 83:9 error "call to 'r_pmf' is ambiguous"
//@ diag: 64:24 note "candidate function [with T = TFalse]"
//@ diag: 65:25 note "candidate function [with T = TFalse]"
//@ diag: 84:9 error "call to 'r_pmf_nx' is ambiguous"
//@ diag: 67:24 note "candidate function [with T = TTrue]"
//@ diag: 68:25 note "candidate function [with T = TTrue]"
//@ diag: 85:9 error "call to 'r_decay' is ambiguous"
//@ diag: 70:24 note "candidate function [with T = TFalse]"
//@ diag: 71:25 note "candidate function [with T = TFalse]"
//@ diag: 86:9 error "call to 'r_ded' is ambiguous"
//@ diag: 73:24 note "candidate function [with T = TTrue]"
//@ diag: 74:25 note "candidate function [with T = TTrue]"

struct TTrue { static constexpr bool v = true; };
struct TFalse { static constexpr bool v = false; };
struct S {
  void f();
  void fn() noexcept;
};

void g() noexcept;
void h();
void ga(TTrue) noexcept;

template <class T> int r_ref(void (&)());
template <class T> long r_ref(void (&)() noexcept(T::v));

template <class T> int r_ref_nx(void (&)() noexcept);
template <class T> long r_ref_nx(void (&)() noexcept(T::v));

template <class T> int r_ptr(void (*)());
template <class T> long r_ptr(void (*)() noexcept(T::v));

template <class T> int r_ptr_nx(void (*)() noexcept);
template <class T> long r_ptr_nx(void (*)() noexcept(T::v));

template <class T> int r_pmf(void (S::*)());
template <class T> long r_pmf(void (S::*)() noexcept(T::v));

template <class T> int r_pmf_nx(void (S::*)() noexcept);
template <class T> long r_pmf_nx(void (S::*)() noexcept(T::v));

template <class T> int r_decay(void());
template <class T> long r_decay(void() noexcept(T::v));

template <class T> int r_ded(void (&)(T));
template <class T> long r_ded(void (&)(T) noexcept(T::v));

void use() {
  (void)r_ref<TTrue>(g);
  (void)r_ref<TFalse>(g);
  (void)r_ref_nx<TTrue>(g);
  (void)r_ptr<TFalse>(h);
  (void)r_ptr<TFalse>(g);
  (void)r_ptr_nx<TTrue>(g);
  (void)r_pmf<TFalse>(&S::f);
  (void)r_pmf_nx<TTrue>(&S::fn);
  (void)r_decay<TFalse>(h);
  (void)r_ded(ga);
}
