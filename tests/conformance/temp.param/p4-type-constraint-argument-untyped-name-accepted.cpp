// [temp.names]/5: a dependent qualified name without `template` is no
// template, so `E<Z *>::D` does not fit a template template parameter. kiln
// reads a type there, as `D` is also a class template in scope, and leaves
// the argument to the specialization (WP-6030). The cure is WP-6284.
//@ expect: compile-fail
//@ std: c++20
//@ xfail(kiln): an unused type-constraint with a dependent name read as a type is accepted (WP-6284)
//@ diag: 14:18 error "template argument for template template parameter must be a class template or type alias template"
template <class T, template <class> class C> concept Fits = true;
template <class Z> struct D {};
template <class Z> struct E : D<Z> {
  // With `template` it is valid.
  template <Fits<E<Z *>::template D> T> static int valid(T);
  template <Fits<E<Z *>::D> T> static int unused(T);
};
E<int> e;
