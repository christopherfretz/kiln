// [over.ics.list]/10 and [dcl.init.list]/3.9 with [dcl.init.ref]/4: a reference to an
// array of unknown bound and the list `{a}` of one array. If the binding would drop the
// element's `const`, the types are not reference-related, and the list initializes a
// temporary array: `E (&&)[]` takes `{ca}` through E's constructor from a pointer. The
// qualifiers of the referee count at its top level as well: `{q}` binds to
// `const int (*const &)[]` and not to `const int (*const &&)[]` (WP-6525).
//@ expect: run
//@ std: c++20
//@ stdout: 7 7 1
extern "C" int printf(const char *, ...);
struct E {
  int v = 0;
  E() {}
  E(const volatile E *) : v(7) {}
  E(const E &) = default;
};
int first(E (&&r)[]) { return r[0].v; }
int argument() {
  const E ca[2];
  return first({ca});
}
int variable() {
  const E ca[2];
  E(&&r)[] = {ca};
  return r[0].v;
}
int rank(const int (*const &)[]) { return 1; }
int rank(const int (*const &&)[]) { return 2; }
int overload() {
  int(*q)[3] = nullptr;
  return rank({q});
}
int main() { printf("%d %d %d\n", argument(), variable(), overload()); }
