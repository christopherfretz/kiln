// [over.over]/1, /3, [temp.deduct.funcaddr]/2, [dcl.spec.auto],
// [expr.const]/18-20: parameter-mismatch targets do not instantiate an
// undeduced placeholder-return specialization, undefined placeholder-return
// templates stay unresolved in no-target contexts, and no-target contexts
// deduce return types and diagnose body static_asserts and immediate
// functions.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 50:25 error "address of overloaded function 'h' does not match required type 'int (double)'"
//@ diag: 30:34 note "candidate template ignored: could not match"
//@ diag: 34:43 note "candidate template ignored: could not match"
//@ diag: 51:26 error "address of overloaded function 'single_bad' does not match required type 'int (double)'"
//@ diag: 40:24 note "candidate template ignored: could not match"
//@ diag: 52:17 error "address of overloaded function 'h' cannot be static_cast to type 'int (*)(double)'"
//@ diag: 30:34 note "candidate function template"
//@ diag: 34:43 note "candidate function template"
//@ diag: 55:6 error "variable 'up' with type 'auto' has incompatible initializer of type '<overloaded function type>'"
//@ diag: 56:21 error "reference to overloaded function could not be resolved; did you mean to call it?"
//@ diag: 31:24 note "possible target for call"
//@ diag: 35:33 note "possible target for call"
//@ diag: 30:55 error "static assertion failed due to requirement 'sizeof(int) == 0'"
//@ diag: 59:11 note "in instantiation of function template specialization 'A::h<int>' requested here"
//@ diag: 30:65 note "expression evaluates to '4 == 0'"
//@ diag: 62:12 error "cannot take address of consteval function 'ce_h<int>' outside of an immediate invocation"
//@ diag: 44:34 note "declared here"
//@ diag: 63:12 error "cannot take address of immediate function 'esc_h<int>' outside of an immediate invocation"
//@ diag: 45:34 note "declared here"
//@ diag: 45:52 note "'esc_h<int>' is an immediate function because its body contains a call to a consteval function 'sq' and that call is not a constant expression"
namespace A {
template<class T> constexpr auto h(T) { static_assert(sizeof(T) == 0); return 1; }
template<class T> auto undef_h(T);
}
namespace B {
template<class T, class U> constexpr auto h(T, U) { return 2; }
template<class T, class U> auto undef_h(T, U) { return 2; }
}
using namespace A;
using namespace B;

template<class T> auto single_bad(T) { static_assert(sizeof(T) == 0); return 1; }

consteval int sq(int x) { return x * x; }
int g;
template<class T> consteval auto ce_h(T) { return 1; }
template<class T> constexpr auto esc_h(T) { return sq(g); }
template<class T, class U> constexpr auto ce_h(T, U) { return 2; }
template<class T, class U> constexpr auto esc_h(T, U) { return 2; }

// Parameter mismatch: neither A::h<int> nor single_bad<int> is instantiated.
int (*bad_p)(double) = &h<int>;
int (*bad_sp)(double) = &single_bad<int>;
auto bad_cast = static_cast<int (*)(double)>(&h<int>);

// Undefined placeholder return type in no-target contexts.
auto up = &undef_h<int>;
using UD = decltype(&undef_h<int>);

// No-target context instantiates A::h<int> to deduce its return type.
auto p = &h<int>;

// consteval and escalated constexpr auto in no-target contexts.
auto cp = &ce_h<int>;
auto ep = &esc_h<int>;
