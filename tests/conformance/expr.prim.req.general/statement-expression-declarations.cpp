// [expr.prim.req.general], GNU statement expressions: what a statement
// expression in a requires-expression declares is in one lexical list, that of
// its own statement, as in a function (spec/ast.md §6.1; the test runner checks
// the lists of every unit). Not here: a requires-expression in the value of an
// enumerator of a function template's enumeration (WP-6585). WP-5596.
//@ std: c++20
//@ expect: compile-ok
//@ skip(gcc): GCC has no substitution failure in a statement expression
int plain() {
  return requires(int n, struct Q *q) {
    ({
      int m = 1, k(2);
      struct L { int i; } l{3};
      struct R *r = nullptr;
      using U = int;
      enum E { E1 = 4 };
      U z = [] { int inner = 5; return inner; }();
      m + k + l.i + E1 + z + (r != nullptr);
    });
  } ? 7 : 2;
}
template <class T> constexpr int in_template() {
  return requires { ({ T m(3); struct L { int i; } l{3}; 1; }); } ? 7 : 2;
}
static_assert(in_template<int>() == 7 && in_template<int *>() == 2);
int block_enumerator() {
  enum M { X = 1, Y = requires { ({ int m = 3; 1; }); } ? 7 : 2 };
  static_assert(Y == 7);
  return Y;
}
int local_enumerator() {
  struct L { enum M { X = 1, Y = requires { ({ int m = 3; 1; }); } ? 7 : 2 }; };
  static_assert(L::Y == 7);
  return L::Y;
}
