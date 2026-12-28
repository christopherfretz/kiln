// [temp.dep.type]/5, [temp.res.general]/2: calls of a class member in a
// class template with a using-declaration of its own, or with a base that has
// one and is dependent. The instantiation makes the using-declaration
// again, after the redeclaration that adds the default argument. With the
// dependent base (`X`) the name is dependent and the default argument is
// used, as in GCC 13, 14 and 16.1; clang 22 and 19 call m(long), and reject
// the calls in `Y`, where there is no such function. In `Alone` the name is
// not dependent, and clang and GCC give 1, the size of m(long), which is what
// the definition finds: open, WP-6341 (WP-5941 pins both).
//@ expect: run
//@ std: c++20
//@ skip(clang): clang does not see the redeclaration's default argument
//@ stdout: 5 5 5 5 5 5
//@ stdout: 5 5 5 5 5 5
//@ stdout: 4
// clang-format off
extern "C" int printf(const char *, ...);
struct B {
  int m(int, int); char m(long); static int s(int, int); static int s(long);
  int one(int, int); static int one_s(int, int);
};
template <class T> struct N : B { using B::m; using B::s; using B::one; using B::one_s; };
template <class T> struct X : N<T> {
  int a() { return X<T>::m(0); }
  int b() { return X<T>().m(0); }
  int c() { return X<T>::s(0); }
  int d() { return static_cast<X<T> &>(*this).m(0); }
  int e() { return this->m(0); }
  int f() { X x; return x.m(0); }
};
template <class T> struct Y : N<T> {
  int a() { return Y<T>::one(0); }
  int b() { return Y<T>().one(0); }
  int c() { return Y<T>::one_s(0); }
  int d() { return static_cast<Y<T> &>(*this).one(0); }
  int e() { return this->one(0); }
  int f() { Y y; return y.one(0); }
};
template <class T> struct Alone : B { using B::m; int size() { return sizeof(this->m(0)); } };
int B::m(int, int b = 5) { return b; }
char B::m(long) { return 2; }
int B::s(int, int b = 5) { return b; }
int B::s(long) { return 2; }
int B::one(int, int b = 5) { return b; }
int B::one_s(int, int b = 5) { return b; }
int main() {
  X<int> x;
  printf("%d %d %d %d %d %d\n", x.a(), x.b(), x.c(), x.d(), x.e(), x.f());
  Y<int> y;
  printf("%d %d %d %d %d %d\n", y.a(), y.b(), y.c(), y.d(), y.e(), y.f());
  printf("%d\n", Alone<int>().size());
}
