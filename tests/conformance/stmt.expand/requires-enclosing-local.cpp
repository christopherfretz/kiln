// [stmt.expand], [temp.constr.atomic]: enclosing local constants declared
// inside `template for` expansion iterations resolve to the exact iteration's
// local when named in a lambda's or local class member's deferred
// requires-clause (WP-3953).
//@ expect: compile-ok
//@ std: c++26
//@ skip(clang): clang 22 does not implement expansion statements

template <class T>
auto h_first() {
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    if constexpr (I == 1)
      return [](auto v) requires (K == 10) { return v; };
  }
}

template <class T>
auto h_second() {
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    if constexpr (I == 2)
      return [](auto v) requires (K == 20) { return v; };
  }
}

template <class T>
auto h_iter_var() {
  template for (constexpr int I : {1, 2}) {
    if constexpr (I == 1)
      return [](auto v) requires (I == 1) { return v; };
  }
}

template <class T>
int h_in_body() {
  int total = 0;
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    total += [](auto v) requires (K == I * 10) { return v + K; }(I);
  }
  return total;
}

template <class T>
auto h_nested_expand() {
  template for (constexpr int I : {1, 2}) {
    static constexpr int A = I * 10;
    template for (constexpr int J : {3, 4}) {
      static constexpr int B = J;
      if constexpr (I == 1 && J == 3)
        return [](auto v) requires (A == 10 && B == 3) { return v; };
    }
  }
}

template <class T>
auto h_nested_lambda() {
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    if constexpr (I == 1)
      return []() {
        return [](auto v) requires (K == 10) { return v; };
      };
  }
}

template <class T>
auto h_local_class() {
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    if constexpr (I == 1) {
      struct S {
        int m(int v) requires (K == 10) { return v; }
      };
      return S{};
    }
  }
}

auto h_nontemplate() {
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    if constexpr (I == 1)
      return [](auto v) requires (K == 10) { return v; };
  }
}

template <class T>
int h_both_iters_ok() {
  int total = 0;
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    total += [](auto) requires (K == 10 || K == 20) { return K; }(0);
    struct LC {
      int f(int) requires (K == 10 || K == 20) { return K; }
      int g(int) requires (I == 1 || I == 2) { return I; }
    };
    total += LC{}.f(0) + LC{}.g(0);
  }
  return total;
}

int a = h_first<int>()(1);
int b = h_second<int>()(2);
int c = h_iter_var<int>()(3);
int d = h_in_body<int>();
int e = h_nested_expand<int>()(4);
int f = h_nested_lambda<int>()()(5);
int g = h_local_class<int>().m(6);
int k = h_nontemplate()(7);
int m = h_both_iters_ok<int>();
