// Expansion statements ([stmt.expand], WP-4313): an expansion statement
// in a non-template function expands its synthetic pattern outside any
// template instantiation frame, keying its per-expansion resolutions to
// the enclosing function (`ex`, `ex_hetero`, `ex_destruct`, `ex_nested`,
// non-generic lambda `operator()`) with zero `spec-miss`. Function
// templates and generic lambdas keep their specialization keys.
//@ written-refs: expansion-stmt.refs
//@ std: c++26
//@ requires: clang>=23
namespace ns {
struct A {
  using T = int;
  int v;
  int m() const { return v; }
};
struct B {
  using T = long;
  long v;
  long m() const { return v; }
};
int& operator+=(int& lhs, A a) { lhs += a.v; return lhs; }
int f(int x) { return x; }
int f(A a) { return a.v; }
int adl_g(A a) { return a.v; }
int adl_g(B b) { return (int)b.v; }
int combine(int a, int b) { return a + b; }
int combine(int a, A b) { return a + b.v; }
int combine(A a, int b) { return a.v + b; }
int combine(A a, A b) { return a.v + b.v; }
} // namespace ns

struct Pair {
  int a;
  ns::A b;
};

int ex(int t) {
  int n = t;
  template for (auto x : {1, 2}) { n += x; }
  return n;
}

int ex_hetero() {
  int n = 0;
  template for (auto x : {1, ns::A{2}}) {
    n += x;
    n += ns::f(x);
  }
  template for (auto x : {ns::A{3}, ns::B{4}}) {
    typename decltype(x)::T y = x.v;
    n += (int)y + (int)x.m() + adl_g(x);
  }
  return n;
}

int ex_destruct() {
  int n = 0;
  Pair p{1, ns::A{2}};
  template for (auto x : p) {
    n += x;
    n += ns::f(x);
  }
  return n;
}

template <class T>
int ex_t(T t) {
  int n = 0;
  template for (auto x : {1, t}) {
    n += x;
    n += ns::f(x);
  }
  return n;
}

int ex_nested() {
  int n = 0;
  template for (auto a : {1, ns::A{2}}) {
    template for (auto b : {3, ns::A{4}}) {
      n += ns::combine(a, b);
    }
  }
  return n;
}

template <class T>
int ex_nested_t(T t) {
  int n = 0;
  template for (auto a : {1, t}) {
    template for (auto b : {3, t}) {
      n += ns::combine(a, b);
    }
  }
  return n;
}

int ex_generic_lambda() {
  auto g = [](auto y) {
    int n = 0;
    template for (auto x : {1, ns::A{2}}) {
      n += ns::combine(x, y);
    }
    return n;
  };
  return g(0) + g(ns::A{5});
}

int use = ex(0) + ex_hetero() + ex_destruct() + ex_t(ns::A{1}) + ex_nested()
        + ex_nested_t(ns::A{1}) + ex_generic_lambda();
