// [expr.prim.lambda.closure]/9: a captureless generic lambda's trailing
// requires-clause may name the call operator's parameters (including decayed
// array parameters) when converting to a function pointer, both outside and
// inside a template (WP-3718).
//@ expect: run
struct A {
  int v;
  int m() const { return v; }
};

template <class T> int via_template(T x) {
  auto lt = []<class U>(U u) requires requires { u.m(); } { return u; };
  T (*fpt)(T) = lt;
  auto lt2 = [](auto u) requires (sizeof(u) == sizeof(T)) { return u; };
  T (*fpt2)(T) = lt2;
  return fpt(x).m() + fpt2(x).m();
}

int main() {
  auto l = []<class U>(U u) requires requires { u.m(); } { return u; };
  A (*fp)(A) = l;
  auto l2 = [](auto u) requires (sizeof(u) > 0) { return u; };
  int (*fp2)(int) = l2;
  auto l3 = []<class U>(U u[4]) requires (sizeof(u) == sizeof(U*)) { return u; };
  int *(*fp3)(int *) = l3;
  int arr[4] = {1, 2, 3, 4};
  if (fp(A{7}).m() != 7) return 1;
  if (fp2(42) != 42) return 2;
  if (fp3(arr) != arr) return 3;
  if (via_template(A{5}) != 10) return 4;
  return 0;
}
