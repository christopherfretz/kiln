// [dcl.link], [temp.pre]/4, -Wextern-c-compat (WP-3958): an empty or
// zero-sized C-like struct or union inside an `extern "C"` context warns
// that it has size 0 in C and non-zero size in C++; templates inside
// `extern "C"` require C++ linkage, and a struct whose only member is a
// variable, class, type-alias, or friend class template still triggers
// -Wextern-c-compat (while a member or friend function template does not,
// matching clang). Non-empty structs, `class`, and structs with C++ members
// do not warn.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 46:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 47:3 warning "empty union has size 0 in C, size 1 in C++"
//@ diag: 48:3 warning "struct has size 0 in C, size 1 in C++"
//@ diag: 49:3 warning "struct has size 0 in C, size 1 in C++"
//@ diag: 50:3 warning "struct has size 0 in C, non-zero size in C++"
//@ diag: 53:5 error "templates must have C++ linkage"
//@ diag: 45:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 52:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 56:5 error "templates must have C++ linkage"
//@ diag: 45:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 59:5 error "templates must have C++ linkage"
//@ diag: 45:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 58:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 62:5 error "templates must have C++ linkage"
//@ diag: 45:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 61:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 66:5 error "templates must have C++ linkage"
//@ diag: 45:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 69:24 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 69:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 70:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 77:22 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 79:24 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 84:5 error "templates must have C++ linkage"
//@ diag: 82:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 83:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 89:15 error "templates must have C++ linkage"
//@ diag: 88:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 89:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 90:15 error "templates must have C++ linkage"
//@ diag: 88:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 92:55 warning "empty struct has size 0 in C, size 1 in C++"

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

extern "C" {
  struct F2 { template <class T> friend struct FS; };
  struct F3 { template <class T> friend void ff(T); };
  struct F4 { friend struct NonTemplateFriend; };
  void extern_c_nongeneric_lambda() { auto l = []() { struct Tag {}; return 0; }; l(); }
}
