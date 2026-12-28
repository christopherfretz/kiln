// [except.spec]/13 (WP-5852, WP-6326): the definition of a template that nothing
// instantiates names the constructor of a class whose base or member has a
// constructor defaulted in a class template, not constexpr. The use needs the
// exception specification of both, which instantiates the default member
// initializer, and what that names starts. kiln computes it only for a class
// whose own constructor is defaulted in a class template
// (defaulted-constructor-in-template-run.cpp).
// clang 22 and 19, and kiln before WP-5852: 1 2 3; GCC 14 and kiln: nothing.
//@ expect: run
//@ std: c++17
//@ oracle: none
//@ xfail(kiln): WP-6326, a class around a defaulted constructor that is not constexpr starts nothing in a template's definition
extern "C" int printf(const char *, ...);
int order[16], n;
int start(int i) { return order[n++] = i; }
template <int N> int v = start(N);
struct Plain {
  int k;
  Plain() { k = 1; }
};
template <int N> struct Base {
  int a = v<N>;
  Plain p;
  Base() = default;
};
struct Defaulted : Base<1> {
  Defaulted() = default;
};
template <class T> struct Implicit : Base<2> {
  T t = 0;
};
struct Member {
  Base<3> b;
};
template <class T> int never(T) {
  Defaulted d;
  Implicit<int> i;
  Member m;
  return d.a + i.a + m.b.a;
}
// Fails for kiln's present answer, nothing started, only: any other answer is an XPASS.
int main() {
  bool same = n == 0;
  for (int i = 0; i < n; ++i) printf("%d ", order[i]);
  return same;
}
