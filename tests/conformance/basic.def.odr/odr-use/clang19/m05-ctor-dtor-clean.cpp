// WP-5133 odr-use matrix, M05 (clean twin): [basic.def.odr]/9, [class.dtor]/15: the constructors and destructors an object's initialization and destruction select.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m05-ctor-dtor-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
struct P { P(); P(const P &); P(P &&); ~P(); };
P mk();
struct T { T(int); T(long); };
struct V { int x; };
struct N { N(); ~N(); };
void user() {
  P p = mk(); // a prvalue initializer: no copy or move
  T t(1);     // T(long) not selected
  V v{};      // value-initialization through a trivial default constructor
  new N;      // no delete: ~N() not potentially invoked
  (void)p; (void)t; (void)v;
}
