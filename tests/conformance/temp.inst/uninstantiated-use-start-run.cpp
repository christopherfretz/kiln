// [temp.res.general]/6, [basic.def.odr]/8 (WP-5878): a static data member
// of a specialization named in a template that nothing instantiates is not
// used there, so it is not started. What a template declares at namespace
// scope is not in a dependent context: the initializer of a variable
// template, a template argument and a noexcept operand use the variable
// (as clang; g++ waits for an instantiation).
//@ expect: run
//@ std: c++20
//@ skip(gcc): g++ defers what a template declares at namespace scope
extern "C" int printf(const char *, ...);
bool started[64];
int start(int n) {
  started[n] = true;
  return n;
}
template <int N> struct X { static int m; };
template <int N> int X<N>::m = start(N);
template <int *> struct A {};
template <class> concept Any = true;

// In a dependent declaration context: not used.
template <class T> int body() { return X<1>::m; }
template <class T> struct C {
  int member() { return X<2>::m; }
  int init = X<3>::m;
  static int s;
  static inline int i = X<4>::m;
  A<&X<5>::m> arg;
  void except() noexcept(&X<6>::m != nullptr);
};
template <class T> int C<T>::s = X<7>::m;
template <class T> struct C<T *> : A<&X<8>::m> {};
int c_size = sizeof(C<int>);
template <class T> int discarded() {
  if constexpr (sizeof(T) == 99) return X<9>::m;
  return 0;
}
int d = discarded<int>();
auto generic = [](auto) { return X<10>::m; };
template <class T> int q_lambda = [] { return X<11>::m; }();
struct M {
  template <class T> int member() { return X<12>::m; }
};
// In a default argument or a requires-clause: not used either.
template <class T> int default_arg(T, int = X<13>::m) { return 0; }
template <class T> requires (&X<14>::m != nullptr) void constrained() {}
template <class T> void trailing() requires (&X<15>::m != nullptr) {}
constexpr int first_used = 16;

// At namespace scope: used.
template <class T> int q = X<16>::m;
template <class T> int *q_addr = &X<17>::m;
template <class T> int q_part = 0;
template <class T> int q_part<T *> = X<18>::m;
template <class T> int q_capture = [a = X<19>::m] { return a; }();
struct N {
  template <class T> static inline int q = X<20>::m;
};
template <class T> A<&X<21>::m> returns();
template <class T> using Alias = A<&X<22>::m>;
template <class T, int * = &X<23>::m> struct Param;
template <class T> void except() noexcept(&X<24>::m != nullptr);
template <class T> int default_targ(A<&X<25>::m> = {});
template <class T> requires Any<A<&X<26>::m>> void constrained_targ();
constexpr int last = 26;

int main() {
  int bad = 0;
  for (int n = 1; n <= last; ++n)
    if (started[n] != (n >= first_used)) {
      printf("%d %s\n", n, started[n] ? "started" : "not started");
      bad = 1;
    }
  return bad;
}
