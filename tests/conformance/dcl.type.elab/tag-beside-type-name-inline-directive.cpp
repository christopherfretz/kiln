// [namespace.def.general]/7, [basic.lookup.elab]/1: `struct ::S` finds the
// class of the inline namespace and the class template of the global one, so
// it is ambiguous. GCC 13, 14 and 16.1 reject it. clang does too without the
// using-directive (twin: tag-beside-type-name-inline.cpp).
//@ std: c++17
//@ expect: compile-fail
//@ skip(clang): with the using-directive, clang 19 and 22 take the class
//@ strict-diags
//@ diag: 16:10 error "reference to 'S' is ambiguous"
//@ diag: 12:29 note "candidate found by name lookup is 'i::S'"
//@ diag: 15:27 note "candidate found by name lookup is 'S'"
inline namespace i { struct S {}; }
namespace a { struct S { int x; }; }
using namespace a;
template <class T> struct S {};
struct ::S *p;
