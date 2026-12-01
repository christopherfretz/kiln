// [temp.over.link]/5-6, [temp.param]/15, [expr.prim.lambda.closure]/1: a
// lambda-expression in a default template argument is substituted with
// the template's own parameters when `D<T>` is written in a template
// definition; the redeclarations below must name the same type, so the
// out-of-line definitions match their declarations and `k` has one
// declaration, not two overloads (clang 19 and 22 accept). A regression
// test for WP-3860, whose first version made that closure dependent and
// distinct at each use.
//@ std: c++20
//@ strict-diags
template <class T, int N = [] { return 1; }()> struct D {
  D<T> self();
  static constexpr int v = N;
};
template <class T, int N> D<T> D<T, N>::self() { return {}; }

template <class T> int k(D<T>);
template <class T> int k(D<T> d) { return d.v; }

template <class T> struct H {
  D<T> get();
};
template <class T> D<T> H<T>::get() { return {}; }

int main() {
  D<int> d;
  H<int> h;
  return d.self().v + k(d) + h.get().v - 3;
}
