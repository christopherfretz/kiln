//@ expect: compile-ok
//@ strict-diags
//@ diag: 11:12 warning "explicit specialization cannot have a storage class"
//@ diag: 14:14 warning "explicit specialization cannot have a storage class"
//@ diag: 16:14 warning "explicit specialization cannot have a storage class"
//@ diag: 21:14 warning "explicit specialization cannot have a storage class"
//@ diag: 26:12 warning "explicit specialization cannot have a storage class"
//@ diag: 27:23 warning "explicit specialization cannot have a storage class"
// [temp.expl.spec], Clang's storage class extension (WP-3987).
template<class T> void f(T);
template<> static void f(int) {}
struct S {
  template<class T> static void f(T);
  template<> static void f(int) {}
  template<class T> static constexpr int v = 0;
  template<> static constexpr int v<int> = 1;
};
template<class T> struct A {
  template<class U> static int f(U);
  template<> int f<int>(int);
  template<> static int f<long>(long);
  static void g();
};
A<int> a;
A<long> b;
template<> extern void A<int>::g() {}
template<> template<> extern int A<int>::f(float) { return 0; }
