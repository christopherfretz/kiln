// [dcl.attr.deprecated]/4, [temp.alias], [temp.param] (WP-4850): when a
// deprecation warning is diagnosed inside an instantiated default template
// argument of a selected function template candidate at Clang 22, the
// "in instantiation of default argument for '...'" note is located at the
// function template's latest declaration (not the call site) and the
// "while substituting deduced template arguments into function template '...'"
// note formats undeduced parameters as `(no value)` (naming unnamed parameters
// `$N`), whereas a class template's default argument note stays at the
// template-id use site.
//@ requires: clang>=22
//@ expect: compile-ok
//@ strict-diags
//@ diag: 54:38 warning "'depf' is deprecated: df"
//@ diag: 59:27 note "in instantiation of template type alias 'D' requested here"
//@ diag: 59:37 note "in instantiation of default argument for 'sel1<int>' required here"
//@ diag: 60:10 note "while substituting deduced template arguments into function template 'sel1' [with T = int, $1 = (no value)]"
//@ diag: 53:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 54:38 warning "'depf' is deprecated: df"
//@ diag: 62:29 note "in instantiation of template type alias 'D' requested here"
//@ diag: 62:39 note "in instantiation of default argument for 'sel2<int>' required here"
//@ diag: 63:10 note "while substituting deduced template arguments into function template 'sel2' [with T = int, U = (no value)]"
//@ diag: 53:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 54:38 warning "'depf' is deprecated: df"
//@ diag: 65:27 note "in instantiation of template type alias 'D' requested here"
//@ diag: 65:37 note "in instantiation of default argument for 'sel3<int>' required here"
//@ diag: 66:10 note "while substituting deduced template arguments into function template 'sel3' [with T = int, $1 = (no value)]"
//@ diag: 53:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 54:38 warning "'depf' is deprecated: df"
//@ diag: 68:42 note "in instantiation of template type alias 'D' requested here"
//@ diag: 69:5 note "in instantiation of default argument for 'sel4<int, int>' required here"
//@ diag: 70:10 note "while substituting deduced template arguments into function template 'sel4' [with T = int, $1 = (no value), U = (no value), $3 = (no value)]"
//@ diag: 53:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 54:38 warning "'depf' is deprecated: df"
//@ diag: 72:27 note "in instantiation of template type alias 'D' requested here"
//@ diag: 72:50 note "in instantiation of default argument for 'sel5<int>' required here"
//@ diag: 73:10 note "while substituting deduced template arguments into function template 'sel5' [with T = int, $1 = (no value), Ts = <int, double>]"
//@ diag: 53:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 57:19 warning "'X' is deprecated: sx"
//@ diag: 75:27 note "in instantiation of template type alias 'DX' requested here"
//@ diag: 75:38 note "in instantiation of default argument for 'sel6<S>' required here"
//@ diag: 76:10 note "while substituting deduced template arguments into function template 'sel6' [with T = S, $1 = (no value)]"
//@ diag: 56:22 note "'X' has been explicitly marked deprecated here"
//@ diag: 54:38 warning "'depf' is deprecated: df"
//@ diag: 78:27 note "in instantiation of template type alias 'D' requested here"
//@ diag: 79:30 note "in instantiation of default argument for 'sel7<int>' required here"
//@ diag: 80:10 note "while substituting deduced template arguments into function template 'sel7' [with T = int, $1 = (no value)]"
//@ diag: 53:3 note "'depf' has been explicitly marked deprecated here"
//@ diag: 54:38 warning "'depf' is deprecated: df"
//@ diag: 82:27 note "in instantiation of template type alias 'D' requested here"
//@ diag: 83:1 note "in instantiation of default argument for 'Box<int>' required here"
//@ diag: 53:3 note "'depf' has been explicitly marked deprecated here"

[[deprecated("df")]] int depf(int);
template<class T> using D = decltype(depf(T()));

struct S { using X [[deprecated("sx")]] = int; };
template<class T> using DX = typename T::X;

template<class T, class = D<T>> int sel1(int) { return 1; }
int r1 = sel1<int>(0);

template<class T, class U = D<T>> int sel2(int) { return 1; }
int r2 = sel2<int>(0);

template<class T, class = D<T>> int sel3(T) { return 1; }
int r3 = sel3(0);

template<class T, class = int, class U = D<T>, class = char>
int sel4(T) { return 1; }
int r4 = sel4(0);

template<class T, class = D<T>, class... Ts> int sel5(Ts...) { return 1; }
int r5 = sel5<int>(1, 2.0);

template<class T, class = DX<T>> int sel6(int) { return 1; }
int r6 = sel6<S>(0);

template<class T, class = D<T>> int sel7(int);
template<class T, class> int sel7(int) { return 1; }
int r7 = sel7<int>(0);

template<class T, class = D<T>> struct Box {};
Box<int> b;
