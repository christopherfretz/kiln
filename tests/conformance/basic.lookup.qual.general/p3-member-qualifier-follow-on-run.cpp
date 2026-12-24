// [basic.lookup.qual.general]/2-3, [temp.dep.type]/1.5, /5.4: with `l.AL::m()`
// looked up in the class of the instantiation, its type is not known at the definition, so
// a member access on the result is looked up in the class of that result
// (WP-5792). clang 19 and 22 give these values; g++ 13, 14 and 16.1 keep what the
// definition found (11 11 11), and so did kiln.
//@ expect: run
//@ stdout: chained=22 variable=22 reference=22 | same=11
extern "C" int printf(const char *, ...);
namespace legacy { struct B { int k() { return 1; } }; }
struct B2 { int k() { return 2; } };
struct R1 : legacy::B { int own() { return 10; } };
struct R2 : legacy::B, B2 {
  struct legacy { typedef B2 B; };
  int own() { return 20; }
};
struct F1 { R1 m() { return {}; } };
struct F2 { R2 m() { return {}; } };
using AL = F1;
struct Has : F1, F2 { using AL = F2; };
struct HasNot : F1 {};

template <class T> int chained(T) {
  struct L : T {} l;
  return l.AL::m().legacy::B::k() + l.AL::m().own();
}
template <class T> int variable(T) {
  struct L : T {} l;
  auto x = l.AL::m();
  return x.legacy::B::k() + x.own();
}
template <class T> int reference(T) {
  struct L : T {} l;
  auto &&x = l.AL::m();
  return x.legacy::B::k() + x.own();
}

int main() {
  printf("chained=%d variable=%d reference=%d", chained(Has{}), variable(Has{}), reference(Has{}));
  printf(" | same=%d\n", (chained(HasNot{}) + variable(HasNot{}) + reference(HasNot{})) / 3);
}
