// [expr.prim.lambda.closure], Itanium mangling (WP-4354): an inline variable
// template specialization (`lam<3>`) instantiated while substituting another
// lambda's parameter-declaration-clause (`lam2<3>`) runs inside
// `in_inst_context` (`Sema::lambda_base`), so it must not see the outer
// lambda's unclosed declarator. Its closure keeps its variable mangling
// context (`_ZNK3lamILi3EEMUlvE_clEv`, `linkonce_odr`) instead of falling back
// to internal `$_0`, matching clang 19 and 22.
//@ expect: ir
//@ std: c++20
template <int N> inline auto lam = [] { return N; };
template <int N> inline auto lam2 = [](decltype(lam<N>) x) { return x(); };
template <class T> int k() { return 0; }
int a6() {
  return lam2<3>(lam<3>) + k<decltype(lam<3>)>() + k<decltype(lam2<3>)>();
}

// A nested lambda directly inside a lambda declarator still has no variable
// mangling context (`$_0`).
inline auto decl_inner = [](int x = [] { return 1; }()) { return x; };

// Instantiation triggered from a lambda's template head and chained decltype
// parameter types.
template <int N> inline auto lam3 = []<int M = lam<N>()>(int x) { return x + M; };
template <int N>
inline auto lam4 = [](decltype(lam2<N>) f, decltype(lam<N>) x) { return f(x); };

int extra() {
  return decl_inner() + lam3<4>(5) + lam4<5>(lam2<5>, lam<5>) + k<decltype(lam4<5>)>();
}
