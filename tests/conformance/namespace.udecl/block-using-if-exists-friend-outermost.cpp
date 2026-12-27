// [class.friend]/11, [namespace.udecl]: as block-using-if-exists-friend.cpp,
// in the outermost block of a function and at namespace scope. The friend
// declaration binds no name there either (WP-6501).
//@ skip(clang): clang finds the befriended class in these two scopes and reports a conflict
//@ expect: compile-ok
namespace d {}
int outermost() {
  struct F { friend struct a; };
  using d::a __attribute__((using_if_exists));
  return 1;
}
template <class T> int in_template(T) {
  struct F { friend struct a; };
  using d::a __attribute__((using_if_exists));
  return 1;
}
int use() { return in_template(1); }
struct G { friend struct b; };
using d::b __attribute__((using_if_exists));
