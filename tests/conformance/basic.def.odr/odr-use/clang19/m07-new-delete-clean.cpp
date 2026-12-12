// WP-5133 odr-use matrix, M07 (clean twin): [expr.new], [expr.delete]: the allocation, deallocation and destructor functions a new or delete expression selects.
// Spec: spec/ast.md §29.6; the row's entities have no odr-use and answer not-used. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m07-new-delete-clean.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
typedef decltype(sizeof 0) size_t;
struct K {
  K();
  ~K();
  static void *operator new(size_t);
  static void operator delete(void *);
  static void *operator new[](size_t);
  static void operator delete[](void *);
};
void user(K *p) {
  (void)sizeof(new K);
  (void)sizeof(new K[2]);
  (void)noexcept(delete p);
  (void)noexcept(delete[] p);
}
