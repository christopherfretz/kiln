// [class.compare.secondary]/2: a defaulted friend `!=` of a class with a
// member `==` is not deleted, so a requires-expression that uses it is
// satisfied and the first branch runs. It was deleted, and the program
// silently took the other branch (WP-5610).
//@ expect: run
//@ std: c++20
//@ exit: 7
//@ strict-diags
struct L {
  int v;
  constexpr bool operator==(const L& o) const { return v == o.v; }
  friend constexpr bool operator!=(const L&, const L&) = default;
};
template <class T> constexpr int pick() {
  if constexpr (requires(const T& a) { a != a; }) return 7;
  else return 50;
}
int main() { return pick<L>(); }
