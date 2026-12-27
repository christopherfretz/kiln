// [expr.prim.id.dtor]/2, [temp.res.general]/6: `p->~T()` with a dependent `T`
// and an object of a class that is not dependent. That `T` names the class of
// the object is checked when the template is instantiated: `destroy<Z>` is
// valid, and any other type is an error there. clang 22 and 19 and g++ 14 and
// 16.1 reject the template at its definition, though they accept the same with
// an object of type `int` (`destroy_int`). A row in docs/status/deviations.md
// (WP-5869).
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): clang rejects the definition
//@ skip(gcc): g++ rejects the definition
//@ strict-diags
//@ diag: 29:48 error "destructor type 'int' in object destruction expression does not match the type 'Z' of the object being destroyed"
//@ diag: 33:15 note "in instantiation of function template specialization 'destroy<int>' requested here"
//@ diag: 29:48 error "destructor type 'Other' in object destruction expression does not match the type 'Z' of the object being destroyed"
//@ diag: 34:15 note "in instantiation of function template specialization 'destroy<Other>' requested here"
//@ diag: 29:48 error "destructor type 'Derived' in object destruction expression does not match the type 'Z' of the object being destroyed"
//@ diag: 35:15 note "in instantiation of function template specialization 'destroy<Derived>' requested here"
//@ diag: 30:53 error "the type of object expression ('int') does not match the type being destroyed ('long') in pseudo-destructor expression"
//@ diag: 37:15 note "in instantiation of function template specialization 'destroy_int<long>' requested here"
struct Z {
  virtual ~Z();
};
struct Other {};
struct Derived : Z {};
Z *object();
int *integer();

template <class T> void destroy() { object()->~T(); }
template <class T> void destroy_int() { integer()->~T(); }
template void destroy<Z>();
template void destroy<const Z>();
template void destroy<int>();
template void destroy<Other>();
template void destroy<Derived>();
template void destroy_int<int>();
template void destroy_int<long>();
