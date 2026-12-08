// [dcl.stc]/1, [class.static]/1, [temp.expl.spec]: writing `static` on an
// out-of-class explicit specialization of a member function template is
// ill-formed (`'static' can only be specified inside the class definition`) in
// addition to triggering `-Wexplicit-specialization-storage-class`, across
// non-static/static member templates, nested classes, type aliases, class
// template specializations, namespace-nested classes, and deduced template
// arguments. Non-`static` out-of-class specializations emit neither diagnostic,
// and in-class `static` explicit specializations emit only the storage-class
// warning.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 39:13 warning "explicit specialization cannot have a storage class"
//@ diag: 39:13 error "'static' can only be specified inside the class definition"
//@ diag: 42:13 warning "explicit specialization cannot have a storage class"
//@ diag: 42:13 error "'static' can only be specified inside the class definition"
//@ diag: 45:13 warning "explicit specialization cannot have a storage class"
//@ diag: 45:13 error "'static' can only be specified inside the class definition"
//@ diag: 49:13 warning "explicit specialization cannot have a storage class"
//@ diag: 49:13 error "'static' can only be specified inside the class definition"
//@ diag: 55:25 warning "explicit specialization cannot have a storage class"
//@ diag: 55:25 error "'static' can only be specified inside the class definition"
//@ diag: 61:13 warning "explicit specialization cannot have a storage class"
//@ diag: 61:13 error "'static' can only be specified inside the class definition"
//@ diag: 69:13 warning "explicit specialization cannot have a storage class"
//@ diag: 69:13 error "'static' can only be specified inside the class definition"
//@ diag: 72:13 warning "explicit specialization cannot have a storage class"
//@ diag: 72:13 error "'static' can only be specified inside the class definition"
//@ diag: 81:15 warning "explicit specialization cannot have a storage class"

struct A {
  template <class T> void f(T);
  template <class T> static void s(T);
  struct In {
    template <class T> void h(T);
  };
};

// 1. Non-static member function template.
template <> static void A::f<int>(int) {}

// 2. Static member function template.
template <> static void A::s<int>(int) {}

// 3. Nested class member function template.
template <> static void A::In::h<int>(int) {}

// 4. Via type alias.
using AA = A;
template <> static void AA::f<long>(long) {}

// 5. Class template member function template under `template<> template<>`.
template <class U> struct C {
  template <class T> void f(T);
};
template <> template <> static void C<int>::f<int>(int) {}

// 6. Explicitly specialized class template's member function template.
template <> struct C<char> {
  template <class T> void f(T);
};
template <> static void C<char>::f<int>(int) {}

// 7. Namespace-nested class member function template.
namespace N {
struct B {
  template <class T> void f(T);
};
}
template <> static void N::B::f<int>(int) {}

// 8. Deduced (no explicit `<...>`) member function template specialization.
template <> static void A::f(short) {}

// 9. Positive controls: non-`static` out-of-class specializations emit no
// diagnostics; in-class `static` emits only the storage-class warning.
template <> void A::f<double>(double) {}
template <> void A::s<double>(double) {}

struct InClass {
  template <class T> static void g(T);
  template <> static void g<int>(int) {}
};
