// [basic.lookup.qual.general]/2: `A` of `x->A::m()`, a class template where the expression
// is, and an `x` with an own `operator->`. The instantiation looks `A` up where `x` is of a
// member class or a local class, not of the current instantiation, and where the definition
// does not know the type of `x`: an index with a call of a member function, in a class
// without a dependent base too (WP-5817). clang 19 and 22 accept all four; g++ 13, 14 and
// 16.1 reject every line.
//@ expect: run
//@ stdout: 50 50 50 50
extern "C" int printf(const char *, ...);
struct B1 { int m() { return 49; } };
struct B2 { int m() { return 50; } };
struct X : B1, B2 { using A = B2; };
template <class U> struct A;
template <class T> struct C : T {
  struct M : T {
    M *operator->() { return this; }
    friend int of_friend(M &m) { return m->A::m(); }
  };
  int member_class() { M m; return m->A::m(); }
  int friend_of_member_class() { M m; return of_friend(m); }
  int local_class() {
    struct L : T { L *operator->() { return this; } } l;
    return l->A::m();
  }
};
template <class T> struct D {
  T t;
  T *operator->() { return &t; }
  int zero(int) { return 0; }
  int call(D *a) { return a[zero(0)]->A::m(); }
};
int main() {
  C<X> c;
  D<X> d;
  printf("%d %d %d %d\n", c.member_class(), c.friend_of_member_class(), c.local_class(), d.call(&d));
}
