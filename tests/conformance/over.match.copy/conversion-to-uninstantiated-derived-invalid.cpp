// [over.match.copy]/1.2, [temp.inst]/2: the conversion's result class is
// instantiated to decide whether it is derived from the target; an
// ill-formed instantiation is diagnosed (at the initializer, also in a
// SFINAE context: the class's body is not the immediate context), and the
// invalid class is derived from nothing, so the copy-initialization has
// no viable conversion (WP-5056). Matches clang 19 and 22.
//@ expect: compile-fail
//@ std: c++17
//@ strict-diags
//@ diag: 28:47 error "type 'long' cannot be used prior to '::' because it has no members"
//@ diag: 30:26 note "in instantiation of template class 'D<long>' requested here"
//@ diag: 30:22 error "no viable conversion from 'Src' to 'Meta'"
//@ diag: 27:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'Src' to 'const Meta &' for 1st argument"
//@ diag: 27:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'Src' to 'Meta &&' for 1st argument"
//@ diag: 29:14 note "candidate function"
//@ diag: 32:52 error "static assertion failed due to requirement 'sizeof(long) == 0': E"
//@ diag: 34:11 note "in instantiation of template class 'E<long>' requested here"
//@ diag: 32:62 note "expression evaluates to '8 == 0'"
//@ diag: 34:6 error "no viable conversion from 'Src2' to 'Meta'"
//@ diag: 27:8 note "candidate constructor (the implicit copy constructor) not viable: no known conversion from 'Src2' to 'const Meta &' for 1st argument"
//@ diag: 27:8 note "candidate constructor (the implicit move constructor) not viable: no known conversion from 'Src2' to 'Meta &&' for 1st argument"
//@ diag: 33:15 note "candidate function"
//@ diag: 28:47 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 38:42 note "in instantiation of template class 'D<int>' requested here"
//@ diag: 38:54 note "in instantiation of default argument for 'probe<Src3>' required here"
//@ diag: 40:16 note "while substituting deduced template arguments into function template 'probe' [with T = Src3, $1 = (no value)]"
struct Meta { int d; };
template <class T> struct D : Meta { typename T::nope x; };
struct Src { operator D<long>() const; };
Meta f(Src s) { Meta m = s; return m; }

template <class T> struct E : Meta { static_assert(sizeof(T) == 0, "E"); };
struct Src2 { operator E<long>() const; };
Meta m2 = Src2();

void take(Meta);
struct Src3 { operator D<int>() const; };
template <class T, class = decltype(take(T()))> char probe(int);
template <class T> int probe(...);
int x = sizeof(probe<Src3>(0));
