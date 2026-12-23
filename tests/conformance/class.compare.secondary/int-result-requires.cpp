// [over.match.oper]/10: a `!=` rewritten to an `==` that returns `int` is
// ill-formed. Every compiler accepts the defaulted `!=` of such a class, and
// kiln and clang warn where it is defined. In a requires-expression kiln,
// GCC 14 and GCC 16.1 answer true; clang 19 and 22 answer false the first time
// they are asked, because the warning is a substitution failure (WP-5610).
//@ expect: run
//@ std: c++20
//@ exit: 7
//@ args: -Wno-rewrite-not-bool
//@ skip(clang): the first requires-expression that defines the comparison is not satisfied
struct M; int operator==(const M&, const M&);
struct M { int v; bool operator!=(const M&) const = default; };
struct F { int v; int operator==(const F& o) const { return v == o.v; }
  friend bool operator!=(const F&, const F&) = default; };
template <class T> struct TM { T v; int operator==(const TM& o) const { return v == o.v; }
  bool operator!=(const TM&) const = default; };
int operator==(const M& a, const M& b) { return a.v == b.v; }
template <class T> int pick(const T& a, const T& b) {
  if constexpr (requires(const T& x) { x != x; }) return a != b ? 7 : 1; else return 50;
}
int main() {
  if (pick(M{1}, M{1}) != 1 || pick(F{1}, F{1}) != 1 || pick(TM<int>{1}, TM<int>{1}) != 1) return 2;
  if (pick(M{1}, M{2}) != 7 || pick(F{1}, F{2}) != 7) return 3;
  return pick(TM<int>{1}, TM<int>{2});
}
