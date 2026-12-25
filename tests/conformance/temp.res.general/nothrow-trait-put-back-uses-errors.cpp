// Pins a limit, not a choice (WP-5832, to be corrected by WP-6458). A held
// error (nothrow-trait-put-back-run.cpp) should not print while the template
// that holds the trait has no instantiation. What the definition of an
// implicit member had used before it was put back is not put back with it: a
// member function with a body stays queued, and so does the vtable of a class
// whose virtual destructor was defined. Both are instantiated at the end of
// the file, where the error prints if the type is still incomplete. The
// program is ill-formed, no diagnostic required ([temp.res.general]/6); g++
// accepts it, clang 22 and 19 report the errors at the template.
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): clang diagnoses the error at the template's definition
//@ skip(gcc): g++ gives no diagnostic
//@ strict-diags
//@ diag: 35:36 error "invalid application of 'sizeof' to an incomplete type 'Later'"
//@ diag: 36:27 note "in instantiation of exception specification for '~Throws' requested here"
//@ diag: 37:40 note "in implicit destructor for 'Virtual<Later>' first required here"
//@ diag: 23:8 note "forward declaration of 'Later'"
//@ diag: 27:50 error "invalid application of 'sizeof' to an incomplete type 'Later'"
//@ diag: 27:34 note "in instantiation of exception specification for 'Body' requested here"
//@ diag: 28:40 note "in instantiation of member function 'Body<Later>::Body' requested here"
//@ diag: 23:8 note "forward declaration of 'Later'"
struct Later;

// A constructor with a body.
// (With a declaration instead of the body nothing prints.)
template <class U> struct Body { Body() noexcept(sizeof(U) == 4) {} };
template <class U> struct P { int k = (Body<U>(), 1); };
struct Y { P<Later> p; };
template <class T> int f() { return __is_nothrow_constructible(Y); }

// A virtual destructor, implicit here.
struct Base { virtual ~Base() noexcept(false); };
template <class U>
struct Throws { ~Throws() noexcept(sizeof(U) == 4); };
template <class U> struct Virtual : Base { Throws<U> v; };
template <class U> struct R { int k = (Virtual<U>(), 1); };
struct Z { R<Later> r; };
template <class T> int g() { return __is_nothrow_constructible(Z); }
