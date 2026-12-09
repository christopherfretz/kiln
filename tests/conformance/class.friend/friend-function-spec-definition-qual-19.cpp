// [class.friend]/6: clang 19 twin of friend-function-spec-definition-qual.cpp.
//@ requires: clang<22
//@ expect: compile-fail
//@ strict-diags
//@ diag: 23:15 error "friend function definition cannot be qualified with 'N::'"
//@ diag: 26:15 error "friend function definition cannot be qualified with '::'"
//@ diag: 29:15 error "friend function definition cannot be qualified with 'N::'"
//@ diag: 32:15 error "friend function definition cannot be qualified with 'N::'"
//@ diag: 32:30 error "only special member functions and comparison operators may be defaulted"
//@ diag: 35:15 error "friend function definition cannot be qualified with 'A::'"
//@ diag: 38:15 error "friend function definition cannot be qualified with 'A::'"
//@ diag: 42:15 error "friend function definition cannot be qualified with 'N::'"
//@ diag: 45:15 error "friend function definition cannot be qualified with '::'"
namespace N {
template <class T> void g(T *);
}
template <class T> void g(T *);
struct A {
  template <class T> void f(T);
};

struct B1 {
  friend void N::g<>(B1 *) {}
};
struct B2 {
  friend void ::g<>(B2 *) {}
};
struct B3 {
  friend void N::g<>(B3 *) = delete;
};
struct B4 {
  friend void N::g<>(B4 *) = default;
};
struct B5 {
  friend void A::f<int>(int) {}
};
struct B6 {
  friend void A::f(long) {}
};

template <class U> struct TB1 {
  friend void N::g<>(TB1 *) {}
};
template <class U> struct TB2 {
  friend void ::g<>(TB2 *) {}
};
