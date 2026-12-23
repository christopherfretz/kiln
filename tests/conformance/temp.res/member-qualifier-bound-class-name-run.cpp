// [basic.lookup.qual.general]/2-3, [class.member.lookup]: `Base` in
// `this->Base::o(...)` keeps the written base that the definition found,
// although the other base, `T`, has a member class `Base` of its own. kiln
// looked the name up again in the instantiation of a partial specialization,
// a member class template or a friend and rejected the program ("member
// 'Base' found in multiple base classes of different types", WP-5595).
// clang 19 and 22 and g++ 14 and 16.1 accept it.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 1 1 1 1 1
extern "C" int printf(const char *, ...);
struct Base {
  template <class U> int o(U *) { return 1; }
  int o(int) { return 1; }
  template <class U> int f() { return 1; }
};
struct Other {
  template <class U> int o(U *) { return 2; }
  int o(int) { return 2; }
  template <class U> int f() { return 2; }
};
struct Val {
  struct Base : Other {};
};
template <class T> struct C;
template <class T> struct C<T *> : T, Base {
  int set() { return this->Base::o((T *)0); }
  int id() { return this->Base::template f<T>(); }
};
template <class T> struct O {
  template <class U> struct N : T, Base {
    int set() { return this->Base::o((T *)0); }
  };
};
template <class T> struct F : T, Base {
  friend int fr(F *c) { return c->Base::o((T *)0); }
};
template <class T> struct P : T, Base {
  int set() { return this->Base::o((T *)0); }
};
int main() {
  F<Val> f;
  printf("%d %d %d %d %d\n", C<Val *>().set(), C<Val *>().id(), O<Val>::N<int>().set(), fr(&f),
         P<Val>().set());
}
