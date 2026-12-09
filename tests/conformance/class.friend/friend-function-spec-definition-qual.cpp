// [class.friend]/6: a qualified friend function template specialization
// definition reports the qualified-friend-definition error (clang 22 drops
// trailing '::' except for '::'; the -19 twin checks clang 19).
//@ requires: clang>=22
//@ expect: compile-fail
//@ strict-diags
//@ diag: 25:15 error "friend function definition cannot be qualified with 'N'"
//@ diag: 28:15 error "friend function definition cannot be qualified with '::'"
//@ diag: 31:15 error "friend function definition cannot be qualified with 'N'"
//@ diag: 34:15 error "friend function definition cannot be qualified with 'N'"
//@ diag: 34:30 error "only special member functions and comparison operators may be defaulted"
//@ diag: 37:15 error "friend function definition cannot be qualified with 'A'"
//@ diag: 40:15 error "friend function definition cannot be qualified with 'A'"
//@ diag: 44:15 error "friend function definition cannot be qualified with 'N'"
//@ diag: 47:15 error "friend function definition cannot be qualified with '::'"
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
