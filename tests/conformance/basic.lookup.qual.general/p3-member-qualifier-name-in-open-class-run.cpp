// [basic.lookup.qual.general]/2-3, [temp.dep.type]/7.3: `N` of `x.N::Only::only()` is
// found at the definition in the class of `x`, but that class is a member class of
// a template, which `C<int>` replaces: its `N` has the `Only` that the
// definition's `N` lacks (WP-5792). clang 19 and 22 and g++ 14 accept this: 2.
//@ expect: run
//@ stdout: call 2, data 2, template 2
extern "C" int printf(const char *, ...);
struct B1 { int m() { return 1; } };
struct B2 {
  int d = 2;
  int only() { return 2; }
  template <class U> int t() { return 2; }
};
struct HN { struct N { using B = B2; using Only = B2; }; };
struct HO { struct N { using B = B1; }; };
struct X : B1, B2, HN {};
template <class T> struct C {
  struct M : B1, HO {};
  int call() { M x; return x.N::Only::only(); }
  int data() { M x; return x.N::Only::d; }
  int templ() { M x; return x.N::Only::template t<int>(); }
};
template <> struct C<int>::M : X {};
int main() {
  C<int> c;
  printf("call %d, data %d, template %d\n", c.call(), c.data(), c.templ());
}
