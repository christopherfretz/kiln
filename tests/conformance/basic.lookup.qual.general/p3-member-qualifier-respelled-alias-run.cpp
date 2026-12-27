// Reduced from real code. [basic.lookup.qual.general]/2-3, [temp.dep.type]/1.5, /5.4:
// `l` is of a local class with the dependent base `T`, so the first name of the
// qualifier is looked up again in that class: `acme` is `HasAcme::acme` there and
// `l.acme::Base::m()` calls `legacy::OB::m`. `HasAcme` has no `legacy`, so
// `l.legacy::Base` stays, and after `::` nothing is looked up in the class. The
// three spellings are thus not interchangeable (WP-5792). clang 19 and 22 give
// these values; g++ 13, 14 and 16.1 give 1 for each, and so did kiln.
//@ expect: run
//@ std: c++17
//@ stdout: legacy=1 acme=2 rooted=1 | legacy=1 acme=2 rooted=1
extern "C" int printf(const char *, ...);

namespace legacy {
struct B { int m() { return 1; } };
struct OB { int m() { return 2; } };
typedef B Base;
}  // namespace legacy
namespace acme { using legacy::Base; }
struct HasAcme { struct acme { typedef legacy::OB Base; }; };

template <class T> int in_legacy(T) {
  struct L : T, legacy::B, legacy::OB {} l;
  return l.legacy::Base::m();
}
template <class T> int in_acme(T) {
  struct L : T, legacy::B, legacy::OB {} l;
  return l.acme::Base::m();
}
template <class T> int rooted(T) {
  struct L : T, legacy::B, legacy::OB {} l;
  return l.::acme::Base::m();
}
template <class T> int p_in_legacy(T) {
  struct L : T, legacy::B, legacy::OB {} l;
  L *p = &l;
  return p->legacy::Base::m();
}
template <class T> int p_in_acme(T) {
  struct L : T, legacy::B, legacy::OB {} l;
  L *p = &l;
  return p->acme::Base::m();
}
template <class T> int p_rooted(T) {
  struct L : T, legacy::B, legacy::OB {} l;
  L *p = &l;
  return p->::acme::Base::m();
}

int main() {
  HasAcme h;
  printf("legacy=%d acme=%d rooted=%d", in_legacy(h), in_acme(h), rooted(h));
  printf(" | legacy=%d acme=%d rooted=%d\n", p_in_legacy(h), p_in_acme(h), p_rooted(h));
}
