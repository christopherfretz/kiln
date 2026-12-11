// [expr.const]/13-14, [temp.arg.nontype] (C++23 pre-P4101R1): non-dependent
// non-type template arguments and constexpr initializers naming an escalated
// function specialization inside a template definition must instantiate and
// check escalation rather than accepting an uninstantiated specialization.
// Also covers forward-declared specializations defined before instantiation.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 56:36 error "non-type template argument is not a constant expression"
//@ diag: 56:36 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 49:33 note "declared here"
//@ diag: 59:38 error "non-type template argument is not a constant expression"
//@ diag: 59:38 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 49:33 note "declared here"
//@ diag: 62:38 error "non-type template argument is not a constant expression"
//@ diag: 62:38 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 49:33 note "declared here"
//@ diag: 65:37 error "non-type template argument is not a constant expression"
//@ diag: 65:37 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 49:33 note "declared here"
//@ diag: 67:37 error "non-type template argument is not a constant expression"
//@ diag: 67:37 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 49:33 note "declared here"
//@ diag: 69:37 error "non-type template argument is not a constant expression"
//@ diag: 69:37 note "reference to a consteval declaration is not a constant expression"
//@ diag: 49:33 note "declared here"
//@ diag: 71:42 error "non-type template argument is not a constant expression"
//@ diag: 71:42 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 49:33 note "declared here"
//@ diag: 73:33 error "non-type template argument is not a constant expression"
//@ diag: 74:35 note "while checking a default template argument used here"
//@ diag: 73:33 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 49:33 note "declared here"
//@ diag: 77:51 error "cannot take address of immediate function 'a<int>' outside of an immediate invocation"
//@ diag: 49:33 note "declared here"
//@ diag: 49:47 note "'a<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
//@ diag: 77:46 error "constexpr variable 'p' must be initialized by a constant expression"
//@ diag: 77:46 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 49:33 note "declared here"
//@ diag: 79:56 error "constexpr variable 'p' must be initialized by a constant expression"
//@ diag: 79:56 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 49:33 note "declared here"
//@ diag: 82:36 error "non-type template argument is not a constant expression"
//@ diag: 84:15 note "in instantiation of function template specialization 'hf<int>' requested here"
//@ diag: 82:36 note "pointer to a consteval declaration is not a constant expression"
//@ diag: 83:33 note "declared here"
consteval int sq(int x) { return x * x; }
int g;
template<class T> constexpr int a(T) { return sq(g); }
struct W { int(*p)(int); };
template<class T, int(*)(int)> struct Y {};
template<class T, int(&)(int)> struct Yr {};
template<class T, W> struct YW {};
template<class T, int(*)(int)> int v = 1;

template<class T> void h1() { Y<T, &a<int>> y; (void)y; }
template void h1<int>();

template<class T> void h2() { Y<int, &a<int>> y; (void)y; }
template void h2<int>();

template<class T> struct H3 { Y<int, &a<int>> y; };
H3<int> h3;

template<class T> using H4 = Y<int, &a<int>>;

template<class T> void h5() { YW<T, W{&a<int>}> y; (void)y; }

template<class T> void h6() { Yr<T, a<int>> y; (void)y; }

template<class T> int h7() { return v<T, &a<int>>; }

template<class T, int(*)(int) = &a<int>> struct Yd {};
template<class T> void h8() { Yd<T> y; (void)y; }
template void h8<int>();

template<class T> void h9() { constexpr auto p = &a<int>; (void)p; }

template<class T> consteval int h10() { constexpr auto p = &a<int>; return p(1); }

template<class T> constexpr int fwd(T);
template<class T> void hf() { Y<T, &fwd<int>> y; (void)y; }
template<class T> constexpr int fwd(T) { return sq(g); }
template void hf<int>();
