// [expr.prim.lambda], [temp.spec.partial], spec/ast.md §18.14.12 (WP-5031):
// Completing a lambda parameter whose type is a class template partial
// specialization wraps `require_complete` in `with_selection_place` using
// `decl_type_performer`, linking the `PartialMatch` key to the written
// template-id row rather than marking it `PLACE_INCOMPLETE (unplaced)`.
//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: lambda-param-partial-place.refs

template <class T> struct fn_ref;
template <class R, class A>
struct fn_ref<R(A)> {
  fn_ref() = default;
  bool operator()(A) const { return true; }
};

void f(int x) {
  auto with_call = [x](int j, fn_ref<bool(int)> pred) {
    (void)x;
    return pred(j);
  };
  auto no_call = [](fn_ref<int(char)> unused) { (void)unused; };
  (void)with_call;
  (void)no_call;
}
