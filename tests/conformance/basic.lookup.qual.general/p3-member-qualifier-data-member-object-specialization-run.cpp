// [temp.dep.type]/10.3: a member class can be explicitly specialized and declare the
// data member with another type. The qualifier in `h.p->A::m()` is then looked up in
// that type at the instantiation (WP-6021): `Other::A` for `S<int>`, the member of the
// dependent base for `S<char>`. g++ 13, 14 and 16.1 agree: the definition has no `A`.
//@ expect: run
//@ stdout: 7 3
extern "C" int printf(const char *, ...);
struct A0 { int m() { return 7; } };
struct Other : A0 { using A = A0; };
struct Base { struct A { int m() { return 3; } }; };
struct A3 : Base::A { using A = Base::A; };
template <class T> struct S : T {
  struct H { S *p; };
  int f(H h) { return h.p->A::m(); }
};
template <> struct S<Other>::H { Other *p; };
int main() {
  Other o;
  S<Other> s;
  S<A3> t;
  printf("%d %d\n", s.f({&o}), t.f({&t}));
}
