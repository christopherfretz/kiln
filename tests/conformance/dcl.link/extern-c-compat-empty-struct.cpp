// [dcl.link], [temp.pre]/4, -Wextern-c-compat (WP-3958): an empty or
// zero-sized C-like struct or union inside an `extern "C"` context warns
// that it has size 0 in C and non-zero size in C++; templates inside
// `extern "C"` require C++ linkage, and a struct whose only member is a
// variable, class, or type-alias member template still triggers
// -Wextern-c-compat (while a member function template does not, matching
// clang). Non-empty structs, `class`, and structs with C++ members do not
// warn.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 40:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 41:3 warning "empty union has size 0 in C, size 1 in C++"
//@ diag: 42:3 warning "struct has size 0 in C, size 1 in C++"
//@ diag: 43:3 warning "struct has size 0 in C, size 1 in C++"
//@ diag: 44:3 warning "struct has size 0 in C, non-zero size in C++"
//@ diag: 47:5 error "templates must have C++ linkage"
//@ diag: 39:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 46:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 50:5 error "templates must have C++ linkage"
//@ diag: 39:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 53:5 error "templates must have C++ linkage"
//@ diag: 39:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 52:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 56:5 error "templates must have C++ linkage"
//@ diag: 39:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 55:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 60:5 error "templates must have C++ linkage"
//@ diag: 39:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 63:24 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 63:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 64:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 71:22 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 73:24 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 78:5 error "templates must have C++ linkage"
//@ diag: 76:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 77:3 warning "empty struct has size 0 in C, size 1 in C++"

extern "C" {
  struct EmptyS {};
  union EmptyU {};
  struct BitField0 { int : 0; };
  struct ZeroArr1 { int a[0]; };
  struct ZeroArr2 { int a[0]; int b[0]; };

  struct OnlyVarTmpl {
    template <class T> static int x;
  };
  struct OnlyFnTmpl {
    template <class T> static void f();
  };
  struct OnlyClassTmpl {
    template <class T> struct Inner {};
  };
  struct OnlyAliasTmpl {
    template <class T> using A = T;
  };
  struct NonEmptyWithVarTmpl {
    int real_field;
    template <class T> static int x;
  };

  struct NestedEmpty { struct Inner {}; };
  struct EnumOnly { enum E { A }; };

  struct NonEmpty { int a; };
  class EmptyClass {};
  struct HasStatic { static int x; };
  struct HasMethod { void m(); };
  struct HasTypedef { typedef int T; };
  namespace InnerN { struct NsEmpty {}; }
  extern "C++" { struct CppEmpty {}; }
  void extern_c_fn() { struct LocalEmpty {}; }
}

extern "C" void extern_c_local_tmpl() {
  struct LocalVarTmpl {
    template <class T> static int x;
  };
}
