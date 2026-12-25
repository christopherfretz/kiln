// [temp.dep.type]/1.3, /10.3: `C` has no dependent base, and still an instantiation can
// find another `legacy` for `h.p->legacy::B::m()`: the explicit specialization of the
// member class gives `h.p` the class `Other`, which has its own (50), as in clang 19 and
// 22 (WP-6021). `C<char>` has no such specialization, and `this->` keeps the
// definition's (4). g++ 13, 14 and 16.1 call the definition's member in each: 4
// (docs/status/deviations.md). The written-reference rows of the same program:
// tests/conformance/written_refs/spec-member-qualifier-data-member-no-dependent-base.cpp.
//@ expect: run
//@ stdout: 50 4 4
extern "C" int printf(const char *, ...);
namespace legacy { struct B { int m() { return 4; } }; }
struct OB { int m() { return 50; } };
struct Other : legacy::B, OB { struct legacy { typedef OB B; }; };
template <class T> struct C : legacy::B {
  struct H { C *p; };
  int g(H h) { return h.p->legacy::B::m(); }
  int by_this() { return this->legacy::B::m(); }
};
template <> struct C<int>::H { Other *p; };
int main() {
  Other o;
  C<int> c;
  C<char> d;
  printf("%d %d %d\n", c.g({&o}), d.g({&d}), c.by_this());
}
