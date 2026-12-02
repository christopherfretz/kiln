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
//@ diag: 49:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 50:3 warning "empty union has size 0 in C, size 1 in C++"
//@ diag: 51:3 warning "struct has size 0 in C, size 1 in C++"
//@ diag: 52:3 warning "struct has size 0 in C, size 1 in C++"
//@ diag: 53:3 warning "struct has size 0 in C, non-zero size in C++"
//@ diag: 56:5 error "templates must have C++ linkage"
//@ diag: 48:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 55:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 59:5 error "templates must have C++ linkage"
//@ diag: 48:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 62:5 error "templates must have C++ linkage"
//@ diag: 48:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 61:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 65:5 error "templates must have C++ linkage"
//@ diag: 48:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 64:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 69:5 error "templates must have C++ linkage"
//@ diag: 48:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 72:24 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 72:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 73:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 80:22 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 82:24 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 87:5 error "templates must have C++ linkage"
//@ diag: 85:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 86:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 92:15 error "templates must have C++ linkage"
//@ diag: 91:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 92:3 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 93:15 error "templates must have C++ linkage"
//@ diag: 91:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 95:55 warning "empty struct has size 0 in C, size 1 in C++"
//@ diag: 110:3 warning "struct has size 0 in C, size 1 in C++"
//@ diag: 112:3 warning "union has size 0 in C, size 1 in C++"
//@ diag: 117:3 warning "empty struct has size 0 in C, size 1 in C++"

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

extern "C" {
  struct NonPodVirt { virtual void f(); };
  struct NonPodDtor { ~NonPodDtor(); };
  struct NonPodPriv { private: int x; };
  struct NonPodCtor { NonPodCtor(); };
  struct PodBase { int x; };
  struct NonPodDerived : PodBase {};
  struct ZeroArrVirt { NonPodVirt v[0]; };
  struct ZeroArrDtor { NonPodDtor d[0]; };
  struct ZeroArrPriv { NonPodPriv p[0]; };
  struct ZeroArrCtor { NonPodCtor c[0]; };
  struct ZeroArrDerived { NonPodDerived d[0]; };
  struct ZeroArrPod { PodBase p[0]; };
  union ZeroArrUnionNonPod { NonPodVirt v[0]; };
  union ZeroArrUnionPod { PodBase p[0]; };
}

struct OutOutside { struct InOutside; };
extern "C" {
  struct OutOutside::InOutside {};
}
