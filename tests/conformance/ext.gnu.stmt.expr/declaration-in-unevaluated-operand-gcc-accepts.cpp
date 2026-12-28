// [intro.execution]/5, [basic.def.odr]/2, [temp.inst]/4, /5: an initializer in an
// unevaluated operand is a full-expression, so what it names is instantiated: a
// variable that is not constexpr (v), a constexpr function (c), another function
// (f). A condition counts as such a declaration only where a template is
// instantiated, as in clang 22 and 19. g++ accepts: GCC 13, 14 and 16.1 report
// none of these (WP-5599).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(gcc): g++ accepts
//@ args: -Wno-gnu-statement-expression -Wno-unevaluated-expression -ferror-limit=0
//@ diag: 74:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 78:29 note "in instantiation of function template specialization 'c<int, 2>' requested here"
//@ diag: 74:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 83:27 note "in instantiation of function template specialization 'c<int, 5>' requested here"
//@ diag: 74:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 96:44 note "in instantiation of function template specialization 'c<int, 12>' requested here"
//@ diag: 74:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 101:45 note "in instantiation of function template specialization 'c<int, 15>' requested here"
//@ diag: 74:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 106:33 note "in instantiation of function template specialization 'c<int, 18>' requested here"
//@ diag: 74:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 111:44 note "in instantiation of function template specialization 'c<int, 21>' requested here"
//@ diag: 114:15 note "in instantiation of function template specialization 'condition_if<int>' requested here"
//@ diag: 74:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 117:47 note "in instantiation of function template specialization 'c<int, 24>' requested here"
//@ diag: 120:15 note "in instantiation of function template specialization 'condition_while<int>' requested here"
//@ diag: 74:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 123:48 note "in instantiation of function template specialization 'c<int, 27>' requested here"
//@ diag: 126:15 note "in instantiation of function template specialization 'condition_switch<int>' requested here"
//@ diag: 74:53 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 128:35 note "in instantiation of function template specialization 'c<int, 29>' requested here"
//@ diag: 73:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 77:29 note "in instantiation of variable template specialization 'v<int, 1>' requested here"
//@ diag: 75:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 79:29 note "in instantiation of function template specialization 'f<int, 3>' requested here"
//@ diag: 73:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 82:27 note "in instantiation of variable template specialization 'v<int, 4>' requested here"
//@ diag: 75:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 84:27 note "in instantiation of function template specialization 'f<int, 6>' requested here"
//@ diag: 73:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 87:36 note "in instantiation of variable template specialization 'v<int, 7>' requested here"
//@ diag: 75:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 88:36 note "in instantiation of function template specialization 'f<int, 8>' requested here"
//@ diag: 73:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 91:36 note "in instantiation of variable template specialization 'v<int, 9>' requested here"
//@ diag: 75:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 92:36 note "in instantiation of function template specialization 'f<int, 10>' requested here"
//@ diag: 73:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 95:44 note "in instantiation of variable template specialization 'v<int, 11>' requested here"
//@ diag: 75:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 97:44 note "in instantiation of function template specialization 'f<int, 13>' requested here"
//@ diag: 73:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 100:45 note "in instantiation of variable template specialization 'v<int, 14>' requested here"
//@ diag: 75:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 102:45 note "in instantiation of function template specialization 'f<int, 16>' requested here"
//@ diag: 73:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 105:33 note "in instantiation of variable template specialization 'v<int, 17>' requested here"
//@ diag: 75:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 107:33 note "in instantiation of function template specialization 'f<int, 19>' requested here"
//@ diag: 73:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 110:44 note "in instantiation of variable template specialization 'v<int, 20>' requested here"
//@ diag: 75:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 112:44 note "in instantiation of function template specialization 'f<int, 22>' requested here"
//@ diag: 73:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 116:47 note "in instantiation of variable template specialization 'v<int, 23>' requested here"
//@ diag: 75:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 118:47 note "in instantiation of function template specialization 'f<int, 25>' requested here"
//@ diag: 73:34 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 122:48 note "in instantiation of variable template specialization 'v<int, 26>' requested here"
//@ diag: 75:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 124:48 note "in instantiation of function template specialization 'f<int, 28>' requested here"
template<class T, int N> int v = T::none;
template<class T, int N> constexpr int c() { return T::none; }
template<class T, int N> int f() { return T::none; }
void variable() {
    (void)sizeof(({ int n = v<int, 1>; n; }));
    (void)sizeof(({ int n = c<int, 2>(); n; }));
    (void)sizeof(({ int n = f<int, 3>(); n; }));
}
void braced() {
    (void)sizeof(({ int n{v<int, 4>}; n; }));
    (void)sizeof(({ int n{c<int, 5>()}; n; }));
    (void)sizeof(({ int n{f<int, 6>()}; n; }));
}
void reference() {
    (void)sizeof(({ const int &r = v<int, 7>; r; }));
    (void)sizeof(({ const int &r = f<int, 8>(); r; }));
}
void static_variable() {
    (void)sizeof(({ static int n = v<int, 9>; n; }));
    (void)sizeof(({ static int n = f<int, 10>(); n; }));
}
void if_init() {
    (void)sizeof(({ int q = 0; if (int n = v<int, 11>; n) q = 1; q; }));
    (void)sizeof(({ int q = 0; if (int n = c<int, 12>(); n) q = 1; q; }));
    (void)sizeof(({ int q = 0; if (int n = f<int, 13>(); n) q = 1; q; }));
}
void for_init() {
    (void)sizeof(({ int q = 0; for (int n = v<int, 14>; n;) q = 1; q; }));
    (void)sizeof(({ int q = 0; for (int n = c<int, 15>(); n;) q = 1; q; }));
    (void)sizeof(({ int q = 0; for (int n = f<int, 16>(); n;) q = 1; q; }));
}
void array_element() {
    (void)sizeof(({ int a[1] = {v<int, 17>}; a[0]; }));
    (void)sizeof(({ int a[1] = {c<int, 18>()}; a[0]; }));
    (void)sizeof(({ int a[1] = {f<int, 19>()}; a[0]; }));
}
template<class T> void condition_if() {
    (void)sizeof(({ int q = 0; if (int n = v<T, 20>) q = 1; q; }));
    (void)sizeof(({ int q = 0; if (int n = c<T, 21>()) q = 1; q; }));
    (void)sizeof(({ int q = 0; if (int n = f<T, 22>()) q = 1; q; }));
}
template void condition_if<int>();
template<class T> void condition_while() {
    (void)sizeof(({ int q = 0; while (int n = v<T, 23>) q = 1; q; }));
    (void)sizeof(({ int q = 0; while (int n = c<T, 24>()) q = 1; q; }));
    (void)sizeof(({ int q = 0; while (int n = f<T, 25>()) q = 1; q; }));
}
template void condition_while<int>();
template<class T> void condition_switch() {
    (void)sizeof(({ int q = 0; switch (int n = v<T, 26>) { default: q = 1; } q; }));
    (void)sizeof(({ int q = 0; switch (int n = c<T, 27>()) { default: q = 1; } q; }));
    (void)sizeof(({ int q = 0; switch (int n = f<T, 28>()) { default: q = 1; } q; }));
}
template void condition_switch<int>();
void default_argument() {
    (void)sizeof(({ int g(int x = c<int, 29>()); 1; }));
}
