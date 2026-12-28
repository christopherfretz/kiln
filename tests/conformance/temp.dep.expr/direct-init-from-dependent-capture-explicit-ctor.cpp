// [temp.dep.expr]/3, [dcl.init.general]/16.6.2: `S s(x)` where `x` is a by-copy
// capture of a lambda with a dependent explicit object parameter
// (type-dependent with type `const int`, WP-1472) is initialized at
// instantiation, where it is direct-initialization and the explicit `S(int)`
// is a candidate.
//@ expect: run
//@ std: c++23
struct S {
  explicit S(int v) : v(v) {}
  int v;
};
int main() {
  int x = 3;
  auto l = [x](this auto const&) {
    S s(x);
    return s.v;
  };
  return l() == 3 ? 0 : 1;
}
