// [temp.expl.spec], [namespace.def] (WP-3874): redeclaring or defining an
// explicit specialization, partial specialization, member class specialization,
// opaque enumeration, function template specialization, or variable template
// specialization in a later namespace opening (including nested `namespace a::b`
// and `extern "C++" {}`) lists each declaration in the opening where it is
// written and leaves subsequent declarations in that same opening.
//@ expect: ast
//@ std: c++20
//@ skip(clang): clang-ast looks up redeclared ClassTemplateSpecializationDecl ids only in the primary template's specialization list (checked by hand against clang 19 and 22 `-ast-dump`)
namespace legacy {
  template <class T> struct C;
  template <> struct C<char>;
  template <class T> struct P;
  template <class T> struct P<T*>;
  template <class T> struct Outer { struct Inner; };
  template <> struct Outer<int>::Inner;
  enum class E : int;
  enum E2 : int;
  template <class T> int fn();
  template <> int fn<int>();
  template <class T> int var;
  template <> extern int var<int>;
}
namespace legacy {
  template <> struct C<char> { static int f() { return 1; } };
  inline int g() { return 2; }
  template <class T> struct P<T*> { static int fp() { return 1; } };
  template <> struct Outer<int>::Inner { static int fi() { return 1; } };
  enum class E : int;
  enum class E : int { A = 1 };
  enum E2 : int { B = 2 };
  template <> int fn<int>() { return 1; }
  template <> int var<int> = 1;
}
namespace a::b {
  template <class T> struct N;
  template <> struct N<int>;
}
namespace a::b {
  template <> struct N<int> { static int h() { return 3; } };
  inline int k() { return 4; }
}
namespace ext {
  extern "C++" {
    template <class T> struct L;
    template <> struct L<int>;
  }
}
namespace ext {
  extern "C++" {
    template <> struct L<int> { static int fl() { return 5; } };
    inline int gl() { return 6; }
  }
}
