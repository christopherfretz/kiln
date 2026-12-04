// WP-4380: positive overload-resolution and partial-ordering cases with
// dependent and deduced `noexcept` in C++17+:
// - non-noexcept argument drops the `noexcept(true)` candidate
// - function-pointer, PMF, and decayed-function parameters prefer exact match
//   over function-pointer conversion ([over.ics.rank])
// - concrete or dependent `noexcept` beats a deduced `bool B` NTTP
// - consistent dependent `bool B` deduction across template arguments and
//   `noexcept(B)` preserves partial ordering
// - matching substituted dependent `noexcept` expressions preserve partial
//   ordering
//@ expect: run
//@ std: c++17
//@ stdout: 1 2 2 2 2 2 2 1 2 2 2 2 1 1
#include <cstdio>

struct TTrue { static constexpr bool v = true; };
struct TFalse { static constexpr bool v = false; };
template <bool B> struct Tag {};
template <class T> struct Box { static constexpr bool v = true; };
struct S { void fn() noexcept {} };

void g() noexcept {}
void h() {}
void g_ip(int *) noexcept {}
void g_box(Box<int>) noexcept {}
void g_tt(TTrue) noexcept {}
void g_tf(TFalse) noexcept {}

template <class T> int r_ref(void (&)()) { return 1; }
template <class T> int r_ref(void (&)() noexcept(T::v)) { return 2; }

template <class T> int r_ptr(void (*)()) { return 1; }
template <class T> int r_ptr(void (*)() noexcept(T::v)) { return 2; }

template <class T> int r_pmf(void (S::*)()) { return 1; }
template <class T> int r_pmf(void (S::*)() noexcept(T::v)) { return 2; }

template <class T> int r_decay(void()) { return 1; }
template <class T> int r_decay(void() noexcept(T::v)) { return 2; }

template <bool B> int r_b_ref_none(void (&)() noexcept(B)) { return 1; }
template <class T = int> int r_b_ref_none(void (&)()) { return 2; }

template <bool B> int r_b_ref_nx(void (&)() noexcept(B)) { return 1; }
template <class T = int> int r_b_ref_nx(void (&)() noexcept) { return 2; }

template <bool B> int r_b_ptr_none(void (*)() noexcept(B)) { return 1; }
template <class T = int> int r_b_ptr_none(void (*)()) { return 2; }

template <class T, bool B> int r_b_dep(void (&)() noexcept(B)) { return 1; }
template <class T> int r_b_dep(void (&)() noexcept(T::v)) { return 2; }

template <bool B, class T> int r_tag(Tag<B>, void (&)(T) noexcept(B)) { return 1; }
template <bool B, class T> int r_tag(Tag<B>, void (&)(T *) noexcept(B)) { return 2; }

template <class T> int r_box(void (&)(T) noexcept(T::v)) { return 1; }
template <class T> int r_box(void (&)(Box<T>) noexcept(Box<T>::v)) { return 2; }

template <class T = int> int r_conc_nx(void (&)(TTrue) noexcept) { return 1; }
template <class T> int r_conc_nx(void (&)(T) noexcept(T::v)) { return 2; }

template <class T = int> int r_conc_false(void (&)(TFalse)) { return 1; }
template <class T> int r_conc_false(void (&)(T) noexcept(T::v)) { return 2; }

int main() {
  std::printf(
      "%d %d %d %d %d %d %d %d %d %d %d %d %d %d\n",
      r_ref<TTrue>(h),
      r_ptr<TTrue>(g),
      r_pmf<TTrue>(&S::fn),
      r_decay<TTrue>(g),
      r_b_ref_none(g),
      r_b_ref_none(h),
      r_b_ref_nx(g),
      r_b_ptr_none(g),
      r_b_ptr_none(h),
      r_b_dep<TTrue>(g),
      r_tag(Tag<true>{}, g_ip),
      r_box(g_box),
      r_conc_nx(g_tt),
      r_conc_false(g_tf));
}
