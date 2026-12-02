// An out-of-line conversion function definition whose target the
// in-class declaration spelled through other sugar (spec/ast.md §18.9.1,
// spec/sema-templates.md §5.8, WP-3919): a member typedef, an alias
// template, or the other way round. The definition's own target is
// substituted, so its dependent names get their rows keyed by the
// member; a target written through a member typedef names no dependent
// name and gets none.
//@ written-refs: spec-redecl-conversion-sugar.refs
//@ args: -fkiln-written-refs
//@ std: c++20
struct A { struct Y {}; };
template <class T> using Yt = typename T::Y;
template <class T> struct C1 {
  using X = typename T::Y;
  operator X() const;
};
template <class T> C1<T>::operator typename T::Y() const { return {}; }
template <class T> struct C2 {
  operator Yt<T>() const;
};
template <class T> C2<T>::operator typename T::Y() const { return {}; }
template <class T> struct C3 {
  using X = typename T::Y;
  operator typename T::Y() const;
};
template <class T> C3<T>::operator X() const { return {}; }
void use() {
  A::Y y1 = C1<A>{};
  A::Y y2 = C2<A>{};
  A::Y y3 = C3<A>{};
  (void)y1;
  (void)y2;
  (void)y3;
}
