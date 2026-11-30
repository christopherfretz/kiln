// [temp.dep.constexpr], [expr.const]: a lambda-expression in a default
// template argument substituted in a constant-evaluated context gets a
// closure type that is never dependent (clang `TransformLambdaExpr`'s
// `LDK_NeverDependent`), though its body still names the open template
// parameter. Evaluating the call then reaches a value-dependent
// expression, which has no value: the evaluation fails without a note, as
// clang 19 and 22's (`EvaluateCond`, `EvaluateDependentExpr`). GCC 16.1
// accepts these (it defers the default argument). The `if constexpr` case
// is GCC's g++.dg/cpp2a/lambda-uneval16.C (PR c++/101181); kiln crashed on
// its condition, a dependent requires-expression (WP-3845).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 29:27 error "non-type template argument is not a constant expression"
//@ diag: 34:42 note "while checking a default template argument used here"
//@ diag: 35:26 error "non-type template argument is not a constant expression"
//@ diag: 36:44 note "while checking a default template argument used here"
//@ diag: 37:26 error "non-type template argument is not a constant expression"
//@ diag: 38:44 note "while checking a default template argument used here"
//@ diag: 39:26 error "non-type template argument is not a constant expression"
//@ diag: 40:44 note "while checking a default template argument used here"
//@ diag: 41:26 error "non-type template argument is not a constant expression"
//@ diag: 42:44 note "while checking a default template argument used here"
//@ diag: 43:26 error "non-type template argument is not a constant expression"
//@ diag: 44:44 note "while checking a default template argument used here"
//@ diag: 45:26 error "non-type template argument is not a constant expression"
//@ diag: 46:44 note "while checking a default template argument used here"
//@ diag: 47:27 error "non-type template argument is not a constant expression"
//@ diag: 48:44 note "while checking a default template argument used here"
template <class T, bool = [] {
  if constexpr (requires { typename T::type; }) return true;
  return false;
}()>
struct p { using type = void; };
template <class T> using P = typename p<T>::type;
template <class T, int = [] { return sizeof(T); }()> struct p1 { using type = void; };
template <class T> using P1 = typename p1<T>::type;
template <class T, int = [] { int x = sizeof(T); return x; }()> struct p2 { using type = void; };
template <class T> using P2 = typename p2<T>::type;
template <class T, int = [] { while (sizeof(T) > 100) {} return 1; }()> struct p3 { using type = void; };
template <class T> using P3 = typename p3<T>::type;
template <class T, int = [] { switch (sizeof(T)) { default: return 1; } }()> struct p4 { using type = void; };
template <class T> using P4 = typename p4<T>::type;
template <class T, int = [] { int s = 0; for (auto x : T{}) s += x; return s; }()> struct p5 { using type = void; };
template <class T> using P5 = typename p5<T>::type;
template <class T, int = [] { T::f(); return 0; }()> struct p6 { using type = void; };
template <class T> using P6 = typename p6<T>::type;
template <class T, bool = [] { if (requires { typename T::type; }) return true; return false; }()> struct p7 { using type = void; };
template <class T> using P7 = typename p7<T>::type;
int main() {}
