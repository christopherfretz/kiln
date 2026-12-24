// The redeclaration that adds the default argument stands between the
// template and its instantiation. The meaning of the call changes with it,
// so the program is ill-formed, no diagnostic required
// ([temp.res.general]/2). kiln resolves a call with a dependent
// argument at the instantiation, where the default argument is reachable,
// and finds two functions viable, as GCC 13, 14 and 16.1 do. clang keeps
// the declaration the using-declaration named (WP-5941).
//@ expect: compile-fail
//@ diag: 15:54 error "call to member function 'k' is ambiguous"
//@ std: c++20
//@ skip(clang): clang does not see the default argument
// clang-format off
struct K { int k(const void *, int); int k(const void *, ...); };
struct E : K { using K::k; };
template <class T> int pointer(T *p) { E e; return e.k(p); }
int K::k(const void *, int b = 5) { return b; }
int use(int *p) { return pointer(p); }
