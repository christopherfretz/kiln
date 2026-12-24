// [namespace.def.general]/7, [basic.lookup.elab]/1: a class of an inline
// namespace and a typedef-name or template of the enclosing one do not hide
// each other: a reference that finds both is ambiguous.
//@ std: c++17
//@ expect: compile-fail
//@ strict-diags
//@ diag: 15:10 error "reference to 'S' is ambiguous"
//@ diag: 13:29 note "candidate found by name lookup is 'i::S'"
//@ diag: 14:27 note "candidate found by name lookup is 'S'"
//@ diag: 17:10 error "reference to 'T' is ambiguous"
//@ diag: 13:42 note "candidate found by name lookup is 'i::T'"
//@ diag: 16:20 note "candidate found by name lookup is 'T'"
inline namespace i { struct S {}; struct T {}; }
template <class X> struct S {};
struct ::S *p;
template <class X> using T = X;
struct ::T *q;
