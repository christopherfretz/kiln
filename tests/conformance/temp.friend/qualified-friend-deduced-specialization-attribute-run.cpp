// [dcl.meaning.general]/1 (WP-5992): an attribute after the declarator-id
// appertains to the declared function, not to the friend declaration, so
// [dcl.attr.grammar]/7 ("that declaration shall be a definition") does not
// apply: the friend is valid, whether it names a specialization by
// deduction, with a template argument list, or a non-template function.
// Each function reads a private member through its friend. g++ accepts these
// friends too, but says that the attribute appertains to the friend
// declaration and ignores it; it denies `D<int>` access. An attribute at
// the front of the declaration is still an error
// (dcl.attr.grammar/leading-attribute-placement-2.cpp).
//@ expect: run
//@ std: c++20
//@ stdout: 1 2 3 4
//@ skip(clang): clang 19/22 reject the attribute, "an attribute list cannot appear here"
extern "C" int printf(const char *, ...);
class S;
namespace acme {
template <class T> int f(T &t) { return t.m; }
template <class T> int g(T &t) { return t.m + 1; }
int plain(S &);
} // namespace acme
class S {
  friend int ::acme::f [[deprecated]] (S &);
  friend int ::acme::g<> [[deprecated]] (S &);
  friend int ::acme::plain [[deprecated]] (S &);
  int m = 1;
};
template <class U> class D {
  friend int ::acme::f [[deprecated]] (D &);
  int m = 4;
};
int acme::plain(S &s) { return s.m + 2; }
int main() {
  S s;
  D<int> d;
  printf("%d %d %d %d\n", acme::f(s), acme::g(s), acme::plain(s), acme::f(d));
}
