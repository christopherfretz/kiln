// WP-5133 odr-use matrix, M22 (used twin): the `cleanup` attribute copied to an instantiated variable calls the function the instantiation declared from the one it names.
// Spec: spec/ast.md §29.6.5 (D3); each such function is recorded `implicit`. The answer does not depend on the
// clang level: the clang19/ twin shares this golden.
//@ odr-uses: ../m22-cleanup-templates-used.odr
//@ args: -fclang-compat=19 -w
//@ std: c++20
// The function the instantiation declared from the one the copied
// attribute names: a block-scope function declaration, a member of the
// current instantiation, a member of a local class.
void cl(int *);
template <class T> int f7() {
  void cl2(int *);
  int v __attribute__((cleanup(cl2))) = 0;
  int w __attribute__((cleanup(cl))) = 0;
  return v + w;
}
int u7 = f7<int>();
void cl2(int *) {}
template <class T> struct C {
  static void sf(int *) {}
  int g() { int v __attribute__((cleanup(sf))) = 0; return v; }
};
int u8 = C<int>().g();
template <class T> int f9() {
  struct L {
    static void lf(int *) {}
    int m() { int v __attribute__((cleanup(lf))) = 0; return v; }
  };
  return L().m();
}
int u9 = f9<int>();
// A member template of the current instantiation named by the function of a `cleanup` attribute (a
// template-id, a qualified name, `template` disambiguated), in a member function, a member template, a
// nested class and a lambda: the instantiation's specialization is used (implicit). The same
// specializations named in the other kept positions (an array bound, a template argument, by address).
template <void (*)(int *)> struct TF {};
// K2 (cleanup), class template member function
template <class T> struct P1 {
  template <class U> static void a(int *) {}
  template <class U> static void b(int *) {}
  template <class U> static void c(int *) {}
  int m() {
    int v1 __attribute__((cleanup(a<int>))) = 0;
    int v2 __attribute__((cleanup(P1::b<int>))) = 0;
    int v3 __attribute__((cleanup(P1<T>::template c<int>))) = 0;
    return v1 + v2 + v3;
  }
};
int u1 = P1<int>().m();
// K2, member template of a class template
template <class T> struct P2 {
  template <class U> static void a(int *) {}
  template <class U> static void b(int *) {}
  template <class U> static void c(int *) {}
  template <class V> int m() {
    int v1 __attribute__((cleanup(a<int>))) = 0;
    int v2 __attribute__((cleanup(P2::b<int>))) = 0;
    int v3 __attribute__((cleanup(P2<T>::template c<int>))) = 0;
    return v1 + v2 + v3;
  }
};
int u2 = P2<int>().m<long>();
// K2, nested class of a class template
template <class T> struct P3 {
  template <class U> static void a(int *) {}
  struct N {
    template <class U> static void b(int *) {}
    int m() {
      int v1 __attribute__((cleanup(a<int>))) = 0;
      int v2 __attribute__((cleanup(b<int>))) = 0;
      int v3 __attribute__((cleanup(P3<T>::N::template b<long>))) = 0;
      return v1 + v2 + v3;
    }
  };
};
int u3 = P3<int>::N().m();
// K2, lambda in a member function
template <class T> struct P4 {
  template <class U> static void a(int *) {}
  template <class U> static void b(int *) {}
  int m() {
    return [] { int v __attribute__((cleanup(a<int>))) = 0; return v; }() +
           [](auto) { int v __attribute__((cleanup(P4::b<int>))) = 0; return v; }(0);
  }
};
int u4 = P4<int>().m();
// K2, non-template member function of a class template, plain member (control)
template <class T> struct P5 {
  static void a(int *) {}
  int m() { int v __attribute__((cleanup(P5::a))) = 0; return v; }
};
int u5 = P5<int>().m();
// D3, class template member: address of a member template specialization
template <class T> struct D1 {
  template <class U> static void a(int *) {}
  template <class U> static void b(int *) {}
  template <class U> static void c(int *) {}
  template <class U> static void d(int *) {}
  template <class U> static void e(int *) {}
  int m() {
    int x[&a<int> != nullptr ? 2 : 1];
    TF<&b<int>> y;
    TF<&D1::c<int>> z;
    TF<&D1<T>::template d<int>> w;
    TF<e<int>> q;
    (void)y; (void)z; (void)w; (void)q;
    return (int)sizeof x;
  }
};
int ud1 = D1<int>().m();
// D3, member template, nested class, lambda
template <class T> struct D2 {
  template <class U> static void a(int *) {}
  template <class U> static void b(int *) {}
  template <class U> static void c(int *) {}
  template <class V> int m() { TF<&a<int>> y; (void)y; return 0; }
  struct N { int m() { TF<&b<int>> y; (void)y; return 0; } };
  int l() { return [] { TF<&c<int>> y; (void)y; return 0; }(); }
};
int ud2 = D2<int>().m<long>() + D2<int>::N().m() + D2<int>().l();
// D3, plain static member (control)
template <class T> struct D3 {
  static void a(int *) {}
  static void b(int *) {}
  int m() { TF<&a> y; int x[&D3::b != nullptr ? 2 : 1]; (void)y; return (int)sizeof x; }
};
int ud3 = D3<int>().m();
// K2, the specialization the instantiation's member template already has, for a member template of the
// current instantiation named by the function of a `cleanup` attribute: an explicit specialization, one an
// unevaluated operand declared before the use, one declared after it. Each is used (implicit).
template <class T> struct E1 {
  template <class U> static void sf(int *) {}
  int m() {
    int v1 __attribute__((cleanup(sf<int>))) = 0;
    int v2 __attribute__((cleanup(sf<short>))) = 0;
    int v3 __attribute__((cleanup(sf<long>))) = 0;
    return v1 + v2 + v3;
  }
};
template <> template <> void E1<int>::sf<int>(int *) {}
int ue0 = (int)sizeof(&E1<int>::sf<short>);
int ue1 = E1<int>().m();
int ue2 = (int)sizeof(&E1<int>::sf<long>);
