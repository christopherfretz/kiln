// WP-4380: in C++14, `noexcept` is not part of the function type, so templates
// differing only in `noexcept(...)` on function-reference, function-pointer,
// or pointer-to-member-function parameters are ambiguous even when called with
// a `noexcept` function.
//@ expect: compile-fail
//@ std: c++14
//@ strict-diags
//@ diag: 32:9 error "call to 'r_ref' is ambiguous"
//@ diag: 22:24 note "candidate function [with T = TTrue]"
//@ diag: 23:25 note "candidate function [with T = TTrue]"
//@ diag: 33:9 error "call to 'r_ptr' is ambiguous"
//@ diag: 25:24 note "candidate function [with T = TTrue]"
//@ diag: 26:25 note "candidate function [with T = TTrue]"
//@ diag: 34:9 error "call to 'r_pmf' is ambiguous"
//@ diag: 28:24 note "candidate function [with T = TTrue]"
//@ diag: 29:25 note "candidate function [with T = TTrue]"

struct TTrue { static constexpr bool v = true; };
struct S { void fn() noexcept; };
void g() noexcept;

template <class T> int r_ref(void (&)());
template <class T> long r_ref(void (&)() noexcept(T::v));

template <class T> int r_ptr(void (*)());
template <class T> long r_ptr(void (*)() noexcept(T::v));

template <class T> int r_pmf(void (S::*)());
template <class T> long r_pmf(void (S::*)() noexcept(T::v));

void use() {
  (void)r_ref<TTrue>(g);
  (void)r_ptr<TTrue>(g);
  (void)r_pmf<TTrue>(&S::fn);
}
