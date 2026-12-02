// [stmt.expand], [temp.constr.atomic]: an unsatisfied requires-clause naming
// a `template for` iteration's local must be rejected rather than picking
// another iteration's value (WP-3953).
//@ expect: compile-fail
//@ std: c++26
//@ strict-diags
//@ skip(clang): clang 22 does not implement expansion statements
//@ diag: 54:9 error "no matching function for call to object of type"
//@ diag: 33:14 note "candidate template ignored: constraints not satisfied [with v:auto = int]"
//@ diag: 33:35 note "because 'K == 20' (10 == 20) evaluated to false"
//@ diag: 55:9 error "no matching function for call to object of type"
//@ diag: 42:14 note "candidate template ignored: constraints not satisfied [with v:auto = int]"
//@ diag: 42:35 note "because 'K == 10' (20 == 10) evaluated to false"
//@ diag: 56:9 error "no matching function for call to object of type"
//@ diag: 50:14 note "candidate template ignored: constraints not satisfied [with v:auto = int]"
//@ diag: 50:35 note "because 'K == 20' (10 == 20) evaluated to false"
//@ diag: 63:10 error "no matching function for call to object of type"
//@ diag: 93:9 note "in instantiation of function template specialization 'h_both_iters_lambda<int>' requested here"
//@ diag: 63:10 note "candidate template ignored: constraints not satisfied [with auto:1 = int]"
//@ diag: 63:29 note "because 'K == 10' (20 == 10) evaluated to false"
//@ diag: 76:15 error "invalid reference to function 'f': constraints not satisfied"
//@ diag: 94:9 note "in instantiation of function template specialization 'h_both_iters_local_class_k<int>' requested here"
//@ diag: 74:28 note "because 'K == 10' (20 == 10) evaluated to false"
//@ diag: 88:15 error "invalid reference to function 'f': constraints not satisfied"
//@ diag: 95:9 note "in instantiation of function template specialization 'h_both_iters_local_class_i<int>' requested here"
//@ diag: 86:28 note "because 'I == 1' (2 == 1) evaluated to false"

template <class T>
auto h_wrong_first() {
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    if constexpr (I == 1)
      return [](auto v) requires (K == 20) { return v; };
  }
}

template <class T>
auto h_wrong_second() {
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    if constexpr (I == 2)
      return [](auto v) requires (K == 10) { return v; };
  }
}

auto h_wrong_nontemplate() {
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    if constexpr (I == 1)
      return [](auto v) requires (K == 20) { return v; };
  }
}

int a = h_wrong_first<int>()(1);
int b = h_wrong_second<int>()(2);
int c = h_wrong_nontemplate()(3);

template <class T>
int h_both_iters_lambda() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    r += [](auto) requires (K == 10) { return K; }(0);
  }
  return r;
}

template <class T>
int h_both_iters_local_class_k() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    struct LC {
      int f(int) requires (K == 10) { return K; }
    };
    r += LC{}.f(0);
  }
  return r;
}

template <class T>
int h_both_iters_local_class_i() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    struct LC {
      int f(int) requires (I == 1) { return I; }
    };
    r += LC{}.f(0);
  }
  return r;
}

int d = h_both_iters_lambda<int>();
int e = h_both_iters_local_class_k<int>();
int f = h_both_iters_local_class_i<int>();
