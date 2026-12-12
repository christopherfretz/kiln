// WP-5133 odr-use matrix, M07 (used twin): [expr.new], [expr.delete]: the allocation, deallocation and destructor functions a new or delete expression selects.
// Spec: spec/ast.md §29.6; the use of each entity the row names is recorded. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m07-new-delete-used.odr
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
void user() {
  K *p = new K;
  delete p;
  K *q = new K[2];
  delete[] q;
}
