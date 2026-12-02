// [temp.pre]/6: a template, a template explicit specialization and a
// partial specialization shall not have C language linkage. clang's
// "templates must have C++ linkage" (`CheckTemplateDeclScope`), at the
// `template` keyword of the declaration's own head, noting the innermost
// `extern "C"` that lexically encloses it: a function, class, alias or
// variable template in an `extern "C"` block or after a braceless
// `extern "C"`, in a namespace inside one (also a namespace reopened
// there), a member, friend or static data member template of a class
// defined in one, explicit and partial specializations, and out-of-line
// definitions of member templates (at the member's own head). A class
// template's members are not reported again. The accepted side,
// including `extern "C++"` inside `extern "C"`, explicit instantiations,
// concepts, generic lambdas and libstdc++ headers:
// p6-template-cxx-linkage-ok.cpp; abbreviated function templates:
// p6-template-c-linkage-abbreviated.cpp.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ args: -ferror-limit=0
//@ diag: 68:14 error "templates must have C++ linkage"
//@ diag: 68:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 69:14 error "templates must have C++ linkage"
//@ diag: 69:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 73:3 error "templates must have C++ linkage"
//@ diag: 70:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 74:3 error "templates must have C++ linkage"
//@ diag: 70:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 75:3 error "templates must have C++ linkage"
//@ diag: 70:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 76:3 error "templates must have C++ linkage"
//@ diag: 70:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 79:14 error "templates must have C++ linkage"
//@ diag: 79:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 80:14 error "templates must have C++ linkage"
//@ diag: 80:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 81:12 error "templates must have C++ linkage"
//@ diag: 81:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 82:12 error "templates must have C++ linkage"
//@ diag: 82:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 83:29 error "templates must have C++ linkage"
//@ diag: 83:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 84:14 error "templates must have C++ linkage"
//@ diag: 84:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 85:14 error "templates must have C++ linkage"
//@ diag: 85:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 87:1 error "templates must have C++ linkage"
//@ diag: 86:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 93:29 error "templates must have C++ linkage"
//@ diag: 93:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 99:14 error "templates must have C++ linkage"
//@ diag: 99:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 100:14 error "templates must have C++ linkage"
//@ diag: 100:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 101:14 error "templates must have C++ linkage"
//@ diag: 101:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 102:14 error "templates must have C++ linkage"
//@ diag: 102:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 103:14 error "templates must have C++ linkage"
//@ diag: 103:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 104:14 error "templates must have C++ linkage"
//@ diag: 104:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 105:14 error "templates must have C++ linkage"
//@ diag: 105:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 106:14 error "templates must have C++ linkage"
//@ diag: 106:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 107:33 error "templates must have C++ linkage"
//@ diag: 107:1 note "extern \"C\" language linkage specification begins here"
extern "C" { template <class T> int f1(T) { return 1; } }
extern "C" { template <class T> struct C1 {}; }
extern "C" {
struct S1 {
  int m;
  template <class T> int mf(T) { return 0; }
  template <class T> struct MC {};
  template <class T> static int sv;
  template <class T> friend void ff(T);
};
}
extern "C" { template <class T> using A1 = T; }
extern "C" { template <class T> T v1 = T(); }
extern "C" template <class T> int f2(T);
extern "C" template <class T> struct C2;
extern "C" { namespace N1 { template <class T> void f3(); } }
extern "C" { template <template <class> class TT> void f4(); }
extern "C" { template <class T> requires true void f5(T); }
extern "C" {
template <class T> struct C3 {
  template <class U> void g(U);
  struct In { template <class U> void h(U); };
};
}
namespace N3 {}
extern "C" { namespace N3 { template <class T> void f6(); } }
template <class T> int p1(T);
template <class T> int pv = 0;
template <class T> struct P1 {};
struct M1 { template <class T> void f(); template <class T> struct I; };
template <class T> struct Q1 { template <class U> void h(); };
extern "C" { template <> int p1<int>(int); }
extern "C" { template <> int pv<int> = 1; }
extern "C" { template <class T> int pv<T *> = 2; }
extern "C" { template <> struct P1<int> {}; }
extern "C" { template <class T> struct P1<T *> {}; }
extern "C" { template <class T> void M1::f() {} }
extern "C" { template <class T> struct M1::I {}; }
extern "C" { template <> void M1::f<int>() {} }
extern "C" { template <class T> template <class U> void Q1<T>::h() {} }
