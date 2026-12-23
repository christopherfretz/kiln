// [class.compare.secondary]/2: a defaulted friend `!=` of a class with a
// defaulted member `==` is defined and calls it, in the operator form and by
// name (WP-5610, WP-4943). `M`'s `==` counts its calls.
//@ expect: run
//@ std: c++20
//@ strict-diags
struct Y { bool operator==(const Y&) const = default; friend bool operator!=(const Y&, const Y&) = default; };
int calls;
struct M { int v; bool operator==(const M& o) const { ++calls; return v == o.v; } };
struct Z { M m; bool operator==(const Z&) const = default; friend bool operator!=(const Z&, const Z&) = default; };
int main() {
  Y a, b;
  if (a != b || operator!=(a, b)) return 1;
  Z x{{1}}, y{{2}};
  if (!(x != y) || calls != 1) return 2;
  if (operator!=(x, x) || calls != 2) return 3;
}
