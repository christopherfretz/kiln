// [dcl.stc]/1, [class.static]/1, [temp.expl.spec]: writing `static` on an
// out-of-class explicit specialization of a member function template or a
// non-template member function of a class template is ill-formed (`'static' can
// only be specified inside the class definition`) in addition to triggering
// `-Wexplicit-specialization-storage-class`, across non-static/static member
// templates, non-static/static/nested-class non-template members of class
// templates, nested classes, type aliases, class template specializations,
// namespace-nested classes, and deduced template arguments. Non-`static`
// out-of-class specializations emit neither diagnostic, and in-class `static`
// explicit specializations emit only the storage-class warning.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 46:13 warning "explicit specialization cannot have a storage class"
//@ diag: 46:13 error "'static' can only be specified inside the class definition"
//@ diag: 49:13 warning "explicit specialization cannot have a storage class"
//@ diag: 49:13 error "'static' can only be specified inside the class definition"
//@ diag: 52:13 warning "explicit specialization cannot have a storage class"
//@ diag: 52:13 error "'static' can only be specified inside the class definition"
//@ diag: 56:13 warning "explicit specialization cannot have a storage class"
//@ diag: 56:13 error "'static' can only be specified inside the class definition"
//@ diag: 68:25 warning "explicit specialization cannot have a storage class"
//@ diag: 68:25 error "'static' can only be specified inside the class definition"
//@ diag: 71:13 warning "explicit specialization cannot have a storage class"
//@ diag: 71:13 error "'static' can only be specified inside the class definition"
//@ diag: 72:13 warning "explicit specialization cannot have a storage class"
//@ diag: 72:13 error "'static' can only be specified inside the class definition"
//@ diag: 73:13 warning "explicit specialization cannot have a storage class"
//@ diag: 73:13 error "'static' can only be specified inside the class definition"
//@ diag: 79:13 warning "explicit specialization cannot have a storage class"
//@ diag: 79:13 error "'static' can only be specified inside the class definition"
//@ diag: 87:13 warning "explicit specialization cannot have a storage class"
//@ diag: 87:13 error "'static' can only be specified inside the class definition"
//@ diag: 90:13 warning "explicit specialization cannot have a storage class"
//@ diag: 90:13 error "'static' can only be specified inside the class definition"
//@ diag: 102:15 warning "explicit specialization cannot have a storage class"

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

// 5. Class template member function template under `template<> template<>`,
// and non-template member functions (non-static, static, nested class).
template <class U> struct C {
  template <class T> void f(T);
  void g();
  static void sg();
  struct In {
    void h();
  };
};
template <> template <> static void C<int>::f<int>(int) {}

// 6. Non-template member functions of a class template.
template <> static void C<int>::g() {}
template <> static void C<int>::sg() {}
template <> static void C<int>::In::h() {}

// 7. Explicitly specialized class template's member function template.
template <> struct C<char> {
  template <class T> void f(T);
};
template <> static void C<char>::f<int>(int) {}

// 8. Namespace-nested class member function template.
namespace N {
struct B {
  template <class T> void f(T);
};
}
template <> static void N::B::f<int>(int) {}

// 9. Deduced (no explicit `<...>`) member function template specialization.
template <> static void A::f(short) {}

// 10. Positive controls: non-`static` out-of-class specializations emit no
// diagnostics; in-class `static` emits only the storage-class warning.
template <> void A::f<double>(double) {}
template <> void A::s<double>(double) {}
template <> void C<long>::g() {}
template <> void C<long>::sg() {}
template <> void C<long>::In::h() {}

struct InClass {
  template <class T> static void g(T);
  template <> static void g<int>(int) {}
};
