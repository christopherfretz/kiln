// Interface unit for class-scope-spec-linkage-run.cpp (WP-4056):
// - class-scope explicit specialization inside a class template (CWG 727),
//   including nested class-scope explicit specialization, member template,
//   inline member, and a specialization already instantiated in the interface;
// - explicit instantiation definition of a class template containing a
//   class-scope explicit specialization;
// - non-inline and inline explicit specializations of class-template member
//   functions, class templates, and free function templates;
// - class-scope explicit specializations of a member function template and
//   member class template inside a non-template class attached to the module.
export module cssl;

export template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    int k() { return 5; }
    inline int ki() { return 6; }
    template <class V> int tm() { return 7; }
    template <class U2> struct J {};
    template <> struct J<double> {
      int nested_k() { return 8; }
    };
  };
};

export O<short>::I<int> cssl_preinst;

export template <class T> struct E {
  template <class U> struct I {};
  template <> struct I<int> {
    int k() { return 9; }
  };
};
export template struct E<char>;

export template <class T> struct S {
  int f() { return 1; }
  int g() { return 2; }
  int h();
};
template <class T> int S<T>::h() { return 3; }

template <> int S<int>::f() { return 20; }
template <> inline int S<int>::g() { return 21; }
template <> int S<int>::h() { return 22; }

export template <class T> struct C {
  int a() { return 1; }
};
export template <> struct C<int> {
  int in_class() { return 30; }
  inline int in_class_inline() { return 31; }
  int out_of_line();
  int out_of_line_inline();
};
int C<int>::out_of_line() { return 32; }
inline int C<int>::out_of_line_inline() { return 33; }

export template <class T> int ft() { return 40; }
template <> int ft<int>() { return 41; }
template <> inline int ft<double>() { return 42; }

export struct A {
  template <class U> int mt() { return 50; }
  template <> int mt<int>() { return 51; }
  template <> inline int mt<double>() { return 52; }
  template <class U> struct MC {
    int f() { return 60; }
  };
  template <> struct MC<int> {
    int f() { return 61; }
    inline int fi() { return 62; }
  };
};
