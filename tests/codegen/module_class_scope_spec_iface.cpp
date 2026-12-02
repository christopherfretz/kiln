// [temp.expl.spec]/2, [class.mfct]/1, [module.interface] (WP-4056):
// module interface unit defining non-inline explicit specializations
// (strong `external`), a class-scope explicit specialization of a member
// function template and member class template inside a non-template module
// class (strong `external`), and an explicit instantiation definition of a
// class template containing a class-scope explicit specialization (`weak_odr`).
// (clang 19 gives _ZGIW no function attributes; kiln follows clang 22.)
//@ min-oracle: 22
export module mod_css_iface;

export template <class T> struct S {
  int f() { return 1; }
  int g() { return 2; }
};
template <> int S<int>::f() { return 20; }
template <> inline int S<int>::g() { return 21; }

export template <class T> struct C {
  int a() { return 1; }
};
export template <> struct C<int> {
  int in_class() { return 30; }
  inline int in_class_inline() { return 31; }
  int out_of_line();
};
int C<int>::out_of_line() { return 32; }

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

export template <class T> struct E {
  template <class U> struct I {};
  template <> struct I<int> {
    int k() { return 9; }
  };
};
export template struct E<char>;
