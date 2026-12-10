// [temp.inst]/2, [over.best.ics]/6, [over.ics.list]/3, [conv.mem]/2: a
// test whether a class is derived from another instantiates the class
// tested as derived (clang `IsDerivedFrom`), and only it, so a hard error
// in its definition is reported, "requested here" at the argument (the
// list's `{` for a braced argument) (WP-5056). Matches clang 19 and 22.
//@ expect: compile-fail
//@ std: c++17
//@ strict-diags
//@ diag: 22:40 error "type 'long' cannot be used prior to '::' because it has no members"
//@ diag: 27:19 note "in instantiation of template class 'E<long>' requested here"
//@ diag: 27:19 error "no viable conversion from 'E<long>' to 'M'"
//@ diag: 23:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'E<long>' to 'const M &' for 1st argument"
//@ diag: 23:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'E<long>' to 'M &&' for 1st argument"
//@ diag: 24:12 note "passing argument to parameter here"
//@ diag: 22:40 error "type 'short' cannot be used prior to '::' because it has no members"
//@ diag: 28:17 note "in instantiation of template class 'E<short>' requested here"
//@ diag: 28:12 error "no matching function for call to 'take'"
//@ diag: 24:6 note "candidate function not viable: cannot convert initializer list argument to 'M'"
//@ diag: 22:40 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 30:18 note "in instantiation of template class 'E<int>' requested here"
//@ diag: 30:14 error "cannot initialize a variable of type 'int E<int>::*' with an rvalue of type 'int M::*': different classes ('E<int>' vs 'M')"
template <class T> struct E { typename T::nope x; };
struct M { int d; };
void take(M);
extern E<long> x;
extern E<short> y;
void f() { ::take(x); }
void g() { take({y}); }
// The TO class of a pointer-to-member conversion is the derived one.
int E<int>::*q = &M::d;
