// [temp.inst]/4: what the initializer of a declaration in an unevaluated
// operand names is instantiated, also if the declaration needs no constant; the
// other statements of the statement expression name it unevaluated. GCC
// instantiates only variables here (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ args: -Wno-gnu-statement-expression -Wno-unevaluated-expression
//@ diag: 14:44 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 19:32 note "in instantiation of variable template specialization 'v<int, 4>' requested here"
//@ diag: 13:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 18:32 note "in instantiation of function template specialization 'f<int, 3>' requested here"
template<class T, int N> int f() { return T::none; }
template<class T, int N> constexpr int v = T::none;
void g() {
    int a1 = sizeof(({ f<int, 1>(); v<int, 1>; }));
    int a2 = sizeof(({ int n = 0; n = f<int, 2>() + v<int, 2>; n; }));
    int a3 = sizeof(({ int n = f<int, 3>(); n; }));
    int a4 = sizeof(({ int n = v<int, 4>; n; }));
    (void)a1, (void)a2, (void)a3, (void)a4;
}
