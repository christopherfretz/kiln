// [basic.link]/8, [dcl.link]/6: namespace a's own h stands before a template's
// block-scope declaration of int h(int), which conflicts with it, although an
// inline namespace has an extern "C" int h(int) that a template redeclares
// otherwise (extern-c-in-inline-namespace-own-declaration-run.cpp): another
// type, exception specification or storage class, deleted, constexpr. In the
// last one the types differ in the instantiation only. The static one (a5) is
// valid: kiln rejects it without an inline namespace too, where clang and g++
// accept it. WP-6270.
//@ expect: compile-fail
//@ strict-diags
//@ skip(clang): clang adds an error for the static and the deleted function, and accepts the last one
//@ diag: 36:35 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 35:6 note "previous declaration is here"
//@ diag: 42:35 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 41:6 note "previous declaration is here"
//@ diag: 48:35 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 47:11 note "previous declaration is here"
//@ diag: 54:35 error "'h4' is missing exception specification 'noexcept'"
//@ diag: 53:5 note "previous declaration is here"
//@ diag: 60:35 error "function declared in block scope cannot have 'static' storage class"
//@ diag: 61:14 note "in instantiation of function template specialization 'a5::k<int>' requested here"
//@ diag: 66:51 error "call to deleted function 'h6'"
//@ diag: 66:35 note "candidate function has been implicitly deleted"
//@ diag: 72:35 error "non-constexpr declaration of 'h7' follows constexpr declaration"
//@ diag: 71:15 note "previous declaration is here"
//@ diag: 78:35 error "non-constexpr declaration of 'h8' follows consteval declaration"
//@ diag: 77:15 note "previous declaration is here"
//@ diag: 84:35 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 83:6 note "previous definition is here"
//@ diag: 90:35 error "functions that differ only in their return type cannot be overloaded"
//@ diag: 91:14 note "in instantiation of function template specialization 'b::k<int>' requested here"
//@ diag: 89:6 note "previous declaration is here"
namespace a1 {
inline namespace i { extern "C" void f1() { int h1(int); } extern "C" int h1(int); }
long h1(int);
template <class T> int k(T) { int h1(int); return h1(1); }
template int k(int);
}  // namespace a1
namespace a2 {
inline namespace i { extern "C" void f2() { int h2(int); } extern "C" int h2(int); }
void h2(int);
template <class T> int k(T) { int h2(int); return h2(1); }
template int k(int);
}  // namespace a2
namespace a3 {
inline namespace i { extern "C" void f3() { int h3(int); } extern "C" int h3(int); }
const int h3(int);
template <class T> int k(T) { int h3(int); return h3(1); }
template int k(int);
}  // namespace a3
namespace a4 {
inline namespace i { extern "C" void f4() { int h4(int); } extern "C" int h4(int); }
int h4(int) noexcept;
template <class T> int k(T) { int h4(int); return h4(1); }
template int k(int);
}  // namespace a4
namespace a5 {
inline namespace i { extern "C" void f5() { int h5(int); } extern "C" int h5(int); }
static int h5(int);
template <class T> int k(T) { int h5(int); return h5(1); }
template int k(int);
}  // namespace a5
namespace a6 {
inline namespace i { extern "C" void f6() { int h6(int); } extern "C" int h6(int); }
int h6(int) = delete;
template <class T> int k(T) { int h6(int); return h6(1); }
template int k(int);
}  // namespace a6
namespace a7 {
inline namespace i { extern "C" void f7() { int h7(int); } extern "C" int h7(int); }
constexpr int h7(int) { return 2; }
template <class T> int k(T) { int h7(int); return h7(1); }
template int k(int);
}  // namespace a7
namespace a8 {
inline namespace i { extern "C" void f8() { int h8(int); } extern "C" int h8(int); }
consteval int h8(int) { return 2; }
template <class T> int k(T) { int h8(int); return h8(1); }
template int k(int);
}  // namespace a8
namespace a9 {
inline namespace i { extern "C" void f9() { int h9(int); } extern "C" int h9(int); }
auto h9(int) { return 2; }
template <class T> int k(T) { int h9(int); return h9(1); }
template int k(int);
}  // namespace a9
namespace b {
inline namespace i { extern "C" void f0() { int h0(int); } extern "C" int h0(int); }
long h0(int);
template <class T> int k(T) { int h0(T); return h0(1); }
template int k(int);
}  // namespace b
