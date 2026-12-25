// The object of `e.p->legacy::B::m()` is reached through a data member `p` of the member
// class `E`, which has a dependent base and finds `p` in the virtual base `K`. In `C<X>` the
// `p` of `X` hides it ([class.member.lookup]/4), so the object is an `Other`, and `legacy` is
// looked up again in it ([basic.lookup.qual.general]/2-3). No member class is explicitly
// specialized here (WP-6021). GCC keeps the definition's `legacy` and prints 4.
//@ expect: run
//@ stdout: 50
extern "C" int printf(const char *, ...);
namespace legacy { struct B { int m() { return 4; } }; }
struct OB { int m() { return 50; } };
struct Other : legacy::B, OB { struct legacy { typedef OB B; }; };
template <class T> struct C : legacy::B {
  struct K { C *p; };
  struct E : T, virtual K {};
  int g(E &e) { return e.p->legacy::B::m(); }
};
struct X : virtual C<X>::K { Other *p; };
int main() {
  C<X>::E e;
  Other o;
  e.X::p = &o;
  printf("%d\n", C<X>().g(e));
}
