// [namespace.std]/6: synthetic std declarations (inline namespaces, linkage
// specs, non-template forms, dependent templates, deleted overloads).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 27:14 error "taking address of non-addressable standard library function"
//@ diag: 28:14 error "taking address of non-addressable standard library function"
//@ diag: 29:14 error "taking address of non-addressable standard library function"
//@ diag: 30:23 error "taking address of non-addressable standard library function"
//@ diag: 31:32 error "taking address of non-addressable standard library function"
//@ diag: 32:13 error "attempt to use a deleted function"
//@ diag: 22:30 note "'as_const<int>' has been explicitly marked deleted here"
//@ diag: 37:13 error "taking address of non-addressable standard library function"
//@ diag: 41:18 note "in instantiation of function template specialization 'dep<int>' requested here"
namespace std {
inline namespace __v1 {
template <class T> T&& move(T&& x) noexcept { return static_cast<T&&>(x); }
}
extern "C++" {
template <class T> T* addressof(T& x) noexcept { return &x; }
}
template <class T> const T&& as_const(const T&&) = delete;
int&& forward(int& x);
}

void f() {
  auto p1 = &std::move<int&>;
  auto p2 = &std::addressof<int>;
  auto p3 = &std::forward;
  using T1 = decltype(std::forward);
  constexpr bool b1 = noexcept(std::forward);
  auto p4 = &std::as_const<int>;
  (void)p1; (void)p2; (void)p3; (void)p4; (void)b1;
}

template <class T> void dep() {
  auto p = &std::move<T&>;
  (void)p;
}

void trigger() { dep<int>(); }
