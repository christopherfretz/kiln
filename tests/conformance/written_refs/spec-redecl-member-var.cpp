// Member variable templates and variable template redeclarations
// (spec/ast.md §18.9.1, spec/sema-templates.md §5.8, WP-3919): each
// in-class declaration's type is found from its own decl-specifiers and
// keyed by the class; an out-of-line definition's types, the outer
// parameter's and its array bound's, are keyed by the member's
// specialization; a variable template declared `extern` and then defined
// has a row at each declaration.
//@ written-refs: spec-redecl-member-var.refs
//@ args: -fkiln-written-refs
//@ std: c++20
struct A { using X = int; struct Y {}; };
template <class T> struct C {
  template <class U> static typename T::X v1;
  template <class U> static typename T::X v2;
  template <class U> static typename T::X arr[];
  template <class U> static typename T::X ar2[2];
  template <class U> static typename T::X ps;
  template <class U> static typename T::X ps<U *>;
};
template <class T> template <class U> typename T::X C<T>::v1 = 0;
template <class T> template <class U> typename T::X C<T>::v2 = 0;
template <class T> template <class U> typename T::X C<T>::arr[sizeof(typename U::Y)] = {};
template <class T> template <class U> typename T::X C<T>::ar2[2] = {};
template <class T> extern typename T::Y vt;
template <class T> typename T::Y vt{};
int use() {
  auto &r = C<A>::arr<A>;
  (void)r;
  (void)C<A>::ar2<A>;
  (void)vt<A>;
  (void)sizeof(C<A>::ps<int *>);
  return C<A>::v1<int> + C<A>::v2<int>;
}
