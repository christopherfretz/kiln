// Per-opening namespace declaration extents after explicit specializations
// and redeclarations in an earlier opening (spec/ast.md §19.1, WP-3874).
//@ decl-extents: reopened-namespace-specs.extents
//@ std: c++20
namespace legacy {
  template <class T> struct C;
  template <> struct C<char>;
  enum class E : int;
  template <class T> int var;
  template <> extern int var<int>;
}
namespace legacy {
  template <> struct C<char> { static int f() { return 1; } };
  inline int g() { return 2; }
  enum class E : int;
  enum class E : int { A = 1 };
  template <> int var<int> = 1;
}
