// Out-of-line conversion function definitions (spec/ast.md §18.9.1,
// spec/sema-templates.md §5.8, WP-3919) with the conversion type written
// more than once in the class: each definition's type after `operator`
// (through a pointer, a nested name, a member template's) gets its own
// row keyed by the member, none on the in-class declarations.
//@ written-refs: spec-redecl-conversion.refs
//@ args: -fkiln-written-refs
//@ std: c++20
struct A { struct B { struct Y {}; }; struct Y {}; template <class> struct Z {}; };
template <class T> struct C {
  operator typename T::Y() const;
  operator typename T::B::Y() const;
  operator const typename T::Y *() const;
  template <class U> operator A::Z<U>() const;
  typename T::Y m(typename T::Y, typename T::B::Y);
};
template <class T> C<T>::operator typename T::Y() const { typename T::Y y; return y; }
template <class T> C<T>::operator typename T::B::Y() const { return {}; }
template <class T> C<T>::operator const typename T::Y *() const { return nullptr; }
template <class T> template <class U> C<T>::operator A::Z<U>() const { typename T::Y y; (void)y; return {}; }
template <class T> typename T::Y C<T>::m(typename T::Y, typename T::B::Y) { typename T::Y a; return a; }
void use() {
  C<A> c;
  A::Y y = c;
  A::B::Y b = c;
  const A::Y *p = c;
  A::Z<int> z = c;
  c.m(y, b);
  (void)p;
  (void)z;
}
