// An out-of-line conversion function definition (spec/ast.md §18.9.1,
// spec/sema-templates.md §5.8, WP-3919): the type written after its
// `operator` gets its own row, keyed by the member, though its declared
// type comes from the in-class declaration; the in-class declaration's
// row stays keyed by the class. One occurrence in the class.
//@ written-refs: spec-redecl-conversion-once.refs
//@ args: -fkiln-written-refs
//@ std: c++20
struct A { struct Y {}; };
struct B { struct Y {}; };
template <class T> struct C {
  operator typename T::Y() const;
};
template <class U> void z(typename U::Y) {}
template <class T> C<T>::operator typename T::Y() const { return {}; }
void use() { C<A> c; A::Y y = c; (void)y; z<B>({}); }
