// [stmt.expand], [temp.constr.atomic]: an unsatisfied requires-clause naming
// a `template for` iteration's local must be rejected rather than picking
// another iteration's value (WP-3953).
//@ expect: compile-fail
//@ std: c++26
//@ strict-diags
//@ skip(clang): clang 22 does not implement expansion statements
//@ diag: 44:9 error "no matching function for call to object of type"
//@ diag: 23:14 note "candidate template ignored: constraints not satisfied [with v:auto = int]"
//@ diag: 23:35 note "because 'K == 20' (10 == 20) evaluated to false"
//@ diag: 45:9 error "no matching function for call to object of type"
//@ diag: 32:14 note "candidate template ignored: constraints not satisfied [with v:auto = int]"
//@ diag: 32:35 note "because 'K == 10' (20 == 10) evaluated to false"
//@ diag: 46:9 error "no matching function for call to object of type"
//@ diag: 40:14 note "candidate template ignored: constraints not satisfied [with v:auto = int]"
//@ diag: 40:35 note "because 'K == 20' (10 == 20) evaluated to false"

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
