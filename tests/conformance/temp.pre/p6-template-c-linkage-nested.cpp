// [temp.pre]/6 (WP-3986a): templates nested inside an already-diagnosed
// class template, partial specialization, explicit specialization, or
// explicitly specialized member class in the same `extern "C"` block
// (including inside deferred member function bodies) do not emit duplicate
// "templates must have C++ linkage" errors, matching clang 19 and 22.
// Function templates, generic lambdas, and out-of-line non-template member
// classes in `extern "C"` still diagnose nested templates.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 35:3 error "templates must have C++ linkage"
//@ diag: 34:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 36:3 error "templates must have C++ linkage"
//@ diag: 34:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 45:3 error "templates must have C++ linkage"
//@ diag: 34:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 46:3 error "templates must have C++ linkage"
//@ diag: 34:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 47:3 error "templates must have C++ linkage"
//@ diag: 34:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 48:3 error "templates must have C++ linkage"
//@ diag: 34:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 48:46 error "templates must have C++ linkage"
//@ diag: 34:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 49:46 error "templates must have C++ linkage"
//@ diag: 34:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 50:42 error "templates must have C++ linkage"
//@ diag: 34:1 note "extern \"C\" language linkage specification begins here"

template <class T> struct P { struct Inner; };
template <class T> struct Out { struct In; };

extern "C" {
  template <class U> struct A { template <class T> void m(T); };
  template <class U> struct B {
    template <class T> void m(T) {}
    template <class T> struct Inner { template <class V> void n(V); };
    template <class T> friend void ff(T);
    template <class T> friend struct FF;
    template <class T> static int sv;
    template <class T> using Alias = T;
    void g() { struct L { template <class T> void m(T); }; }
  };
  template <class T> struct P<T*> { template <class U> void f(U); };
  template <> struct P<int> { template <class U> void g(U); };
  template <> struct P<int>::Inner { template <class U> void h(U); };
  template <class U> void fn(U) { struct L { template <class T> void m(T); }; }
  void gl() { auto l = [](auto) { struct L { template <class T> void m(T); }; }; }
  template <class T> struct Out<T>::In { template <class U> void m(U); };
}
