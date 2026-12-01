// clang's `enable_if` attribute (clang AttrDocs "enable_if",
// `Expr::EvaluateWithSubstitution`): a call in a template definition whose
// argument is value-dependent (`E(t)`: not type-dependent, so the call is
// resolved there) leaves that parameter without a value; the condition is
// evaluated with the other arguments. Reduced from real code (an error
// handler with `enable_if` overloads); kiln crashed binding the dependent
// argument (WP-3845).
//@ expect: run
//@ strict-diags
struct E {
  int r;
  E(int x) : r(x) {}
};

int handle(bool b, E &&e) __attribute__((enable_if(!__builtin_constant_p(b), " "))) {
  return b ? e.r : 0;
}
int pick(int n, E &&e) __attribute__((enable_if(n == 1, "one"))) { return 100 + e.r; }
int pick(int n, E &&e) { return n + e.r; }

template <class T> int fail(bool b, T t) { return handle(b, E(t)); }
template <class T> int sel(T t) {
  int a = pick(1, E(t));
  int b = pick(2, E(t));
  return a + b;
}

int main() { return fail(true, 1) == 1 && sel(3) == 108 ? 0 : 1; }
