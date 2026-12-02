// WP-3953: repeated calls to a constrained local lambda inside a function
// template hit `sat_cache` keyed by `(tmpl, canonical_args)` even though the
// lambda bypasses the cross-entity `atom_cache` (so distinct `template for`
// iterations stay isolated without regressing repeated-call performance).
//@ args: -fclang-compat=22
//@ inst-report: temp.inst-report-local-lambda-sat-cache.json
constexpr int check_val(int n) { return n > 0 ? n : 0; }

template <class T>
int f() {
  static constexpr int K = sizeof(T);
  auto lam = [](auto v) requires (check_val(K) > 0) { return v; };
  return lam(1) + lam(2) + lam(3) + lam(4) + lam(5);
}

int r = f<int>();
