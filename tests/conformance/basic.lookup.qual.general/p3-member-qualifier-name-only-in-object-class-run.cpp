// [basic.lookup.qual.general]/2-3, [temp.dep.type]/5.2, /5.4: the first name of a
// member access's qualifier is looked up in the object's class. It is dependent, and
// the class of the instantiation decides, if that class is not the current
// instantiation, or is (a local class in its function, /1.5) and has a dependent base
// and no such name (WP-5792).
// Names that only the `N` of the instantiation has: valid, as clang 19 and 22
// say; g++ 13, 14 and 16.1 look in the definition's `N` and reject every one but
// `first_name` and `first_name_member_class`, and so did kiln. In `incomplete` the
// local class is defined after the access, and `X` could supply `N::Only`. `not_instantiated`
// and `incomplete` are templates that are never instantiated: no diagnostic is required
// ([temp.res.general]/6).
//@ expect: run
//@ stdout: member=2 later_name=2 later_name_template_id=2 not_instantiated=3 first_name=2 first_name_member_class=2 incomplete=3
extern "C" int printf(const char *, ...);

struct B1 {
  int m() { return 1; }
  static int s() { return 1; }
  int d = 1;
  template <int I> int f() { return 1; }
  operator int() { return 1; }
  enum { e = 1 };
  char (&r())[1];
};
struct B2 {
  int m() { return 2; }
  static int s() { return 2; }
  int d = 2;
  template <int I> int f() { return 2; }
  operator int() { return 2; }
  enum { e = 2 };
  char (&r())[2];
  int only() { return 2; }
};
namespace N { using B = B1; }
struct HN { struct N { using B = B2; using Only = B2; }; };
struct X : B1, B2, HN {};

namespace member {
template <class T> int g(T t) { struct L : T {} l; return l.N::B::only(); }
int run() { return g(X{}); }
}  // namespace member

namespace later_name {
template <class T> int g(T t) { struct L : T {} l; return l.N::Only::m(); }
int run() { return g(X{}); }
}  // namespace later_name

namespace later_name_template_id {
template <class T> int g(T t) { struct L : T {} l; return l.N::Only::template f<1>(); }
int run() { return g(X{}); }
}  // namespace later_name_template_id

namespace not_instantiated {
template <class T> int g(T) { struct L : T {} l; return l.N::Nope::m(); }
int run() { return 3; }
}  // namespace not_instantiated

namespace incomplete {
template <class T> int g(T) {
  struct L;
  struct K { static int f(L *l) { return l->N::Only::m(); } };
  struct L : T {} l;
  return K::f(&l);
}
int run() { return 3; }
}  // namespace incomplete

namespace first_name {
struct HZ { struct Zed { using B = B2; }; }; struct Y : B1, B2, HZ {};
template <class T> int g(T t) { struct L : T {} l; return l.Zed::B::m(); }
int run() { return g(Y{}); }
}  // namespace first_name

namespace first_name_member_class {
struct HZ { struct Zed { using B = B2; }; };
template <class T> struct A { struct M {}; int g(M x) { return x.Zed::B::m(); } };
template <> struct A<int>::M : B1, B2, HZ {};
int run() { return A<int>{}.g({}); }
}  // namespace first_name_member_class

int main() {
  const char *sep = "";
#define SHOW(c) printf("%s%s=%d", sep, #c, c::run()), sep = " "
  SHOW(member);
  SHOW(later_name);
  SHOW(later_name_template_id);
  SHOW(not_instantiated);
  SHOW(first_name);
  SHOW(first_name_member_class);
  SHOW(incomplete);
  printf("\n");
}
