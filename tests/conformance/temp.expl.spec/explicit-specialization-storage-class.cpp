//@ expect: compile-ok
//@ strict-diags
//@ diag: 8:12 warning "explicit specialization cannot have a storage class"
//@ diag: 11:14 warning "explicit specialization cannot have a storage class"
//@ diag: 13:14 warning "explicit specialization cannot have a storage class"
// [temp.expl.spec], Clang's storage class extension (WP-3987).
template<class T> void f(T);
template<> static void f(int) {}
struct S {
  template<class T> static void f(T);
  template<> static void f(int) {}
  template<class T> static constexpr int v = 0;
  template<> static constexpr int v<int> = 1;
};
