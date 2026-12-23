// [stmt.expand], [temp.constr.atomic]: calling a constrained lambda or
// local-class member in every `template for` iteration produces proper
// unsatisfied-constraint diagnostics for the failing iteration (and zero
// internal errors) in both templates (WP-3975) and non-templates (WP-3981).
//@ expect: compile-fail
//@ std: c++26
//@ strict-diags
//@ skip(clang): clang 22 does not implement expansion statements
//@ diag: 29:10 error "no matching function for call to object of type"
//@ diag: 33:9 note "in instantiation of function template specialization 'tmpl_fail_I<int>' requested here"
//@ diag: 29:10 note "candidate template ignored: constraints not satisfied [with auto:1 = int]"
//@ diag: 29:36 note "because 'I == 1' (2 == 1) evaluated to false"
//@ diag: 40:10 error "no matching function for call to object of type"
//@ diag: 40:10 note "candidate template ignored: constraints not satisfied [with auto:1 = int]"
//@ diag: 40:29 note "because 'K == 1' (2 == 1) evaluated to false"
//@ diag: 50:10 error "no matching function for call to object of type"
//@ diag: 49:14 note "candidate template ignored: constraints not satisfied [with v:auto = int]"
//@ diag: 49:35 note "because 'sizeof (v) == I' (4 == 1) evaluated to false"
//@ diag: 64:15 error "invalid reference to function 'a': constraints not satisfied"
//@ diag: 61:28 note "because 'K == 10' (20 == 10) evaluated to false"
//@ diag: 65:15 error "invalid reference to function 'b': constraints not satisfied"
//@ diag: 62:28 note "because 'I == 1' (2 == 1) evaluated to false"

// WP-3975: template `template for`, iter 1 satisfies `I == 1`, iter 2 fails.
template <class T>
int tmpl_fail_I() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    r += [](auto) -> int requires (I == 1) { return I; }(0);
  }
  return r;
}
int x = tmpl_fail_I<int>();

// WP-3981: non-template `template for`, iter 1 satisfies `K == 1`, iter 2 fails.
int nontempl_fail_K() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I;
    r += [](auto) requires (K == 1) { return K; }(0);
  }
  return r;
}

// WP-3981: non-template `template for`, iter 1 satisfies `sizeof(v) == 4`, iter 2 fails.
int nontempl_fail_sizeof_I() {
  int r = 0;
  template for (constexpr int I : {4, 1}) {
    auto g = [](auto v) requires (sizeof(v) == I) { return 1; };
    r += g(0);
  }
  return r;
}

// WP-3981: non-template `template for`, local class members naming `K` and `I`.
int nontempl_fail_local_class() {
  int r = 0;
  template for (constexpr int I : {1, 2}) {
    static constexpr int K = I * 10;
    struct LC {
      int a(int) requires (K == 10) { return K; }
      int b(int) requires (I == 1) { return I; }
    };
    r += LC{}.a(0);
    r += LC{}.b(0);
  }
  return r;
}
