// [basic.lookup.qual.general]/2-3: the qualifier `N::B` of a destructor name in a
// precompiled header is looked up in the object's class at the instantiation in
// the consumer (WP-5792): the header has to keep it. clang 19 does not look it up
// there.
//@ expect: run
//@ min-oracle: 22
//@ pch: Inputs/member-qualifier-destructor.h
//@ stdout: 2 2 2
extern "C" int printf(const char *, ...);
struct X : B1, B2, HN {};
union U { X x; char c; U() : x() {} ~U() {} };
int main() {
  int d = 0;
  U u;
  u.x.p = u.x.q = &d;
  destroy(&u.x);
  int first = d;
  d = 0;
  U v;
  v.x.p = v.x.q = &d;
  destroy_local<X>(&v.x);
  printf("%d %d %d\n", first, d, call<X>(&u.x));
}
