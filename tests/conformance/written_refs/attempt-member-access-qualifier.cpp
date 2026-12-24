// The first component of a member access's qualifier (`x.eh::m`) has its own
// place when the same component is also written elsewhere (WP-5067,
// spec/ast.md §18.14.12). The written-refs runner checks every link against
// its head.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-member-access-qualifier.refs

// Function, then through an object.
namespace n1 {
template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int g(); };
template <class T> struct C : E<T> {
  using eh = E<T>;
  int f(C &x) { return eh::g() + x.eh::g(); }
};
template struct C<int>;
} // namespace n1

// Through an object, then alone.
namespace n2 {
template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int g(); };
template <class T> struct C : E<T> {
  using eh = E<T>;
  int f(C &x) { return x.eh::g()+eh::g(); }
};
template struct C<int>;
} // namespace n2

// Data member, then through an object.
namespace n3 {
template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int m; };
template <class T> struct C : E<T> {
  using eh = E<T>;
  int f(C &x) { return eh::m + x.eh::m; }
};
template struct C<int>;
} // namespace n3

// Data member, then through a pointer.
namespace n4 {
template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int m; };
template <class T> struct C : E<T> {
  using eh = E<T>;
  int f(C *p) { return eh::m + p->eh::m; }
};
template struct C<int>;
} // namespace n4

// Data member, then through this.
namespace n5 {
template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int m; };
template <class T> struct C : E<T> {
  using eh = E<T>;
  int f() { return eh::m + this->eh::m; }
};
template struct C<int>;
} // namespace n5

// Static member, then a function through an object.
namespace n6 {
template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { static int s; int g(); };
template <class T> struct C : E<T> {
  using eh = E<T>;
  int f(C &x) { return eh::s + x.eh::g(); }
};
template struct C<int>;
} // namespace n6

// Member type, then through an object.
namespace n7 {
template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { typedef int N; int m; };
template <class T> struct C : E<T> {
  using eh = E<T>;
  int f(C &x) { return sizeof(typename eh::N) + x.eh::m; }
};
template struct C<int>;
} // namespace n7

// Statement, then through a parenthesized object.
namespace n8 {
template <class T, bool B = true> struct E;
template <class T> struct E<T, true> { int g(); };
template <class T> struct C : E<T> {
  using eh = E<T>;
  int f() { eh::g(); return (*this).eh::g(); }
};
template struct C<int>;
} // namespace n8

// Call arguments, alone and through an object.
namespace n9 {
template <int N, class T, bool B = __is_empty(T)> struct H;
template <int N, class T> struct H<N, T, true> { T &get(); };
struct F {};
void swap(F &, F &);
template <class T> struct X : H<1, T> {
  using ebo = H<1, T>;
  void s(X &x) { swap(ebo::get(), x.ebo::get()); }
};
template struct X<F>;
} // namespace n9

// Both causes in one expression.
namespace n10 {
template <class T> struct O {
  template <class U, bool B = true> struct E;
  template <class U> struct E<U, true> { int m; };
};
template <class T> struct C : O<T>::template E<T> {
  using eh = typename O<T>::template E<T>;
  int f(C &x) { return eh::m + x.eh::m; }
};
template struct C<int>;
} // namespace n10
