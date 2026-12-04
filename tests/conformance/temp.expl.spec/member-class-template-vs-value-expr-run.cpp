// [temp.expl.spec]/1, [temp.names]/3: template-id vs less-than comparison
// disambiguation when a primary class template, member class of a class
// template, or member class template disagrees with an explicit specialization
// on whether a member is a template or a value (both directions, nested member
// classes, expression vs type-id contexts).
// WP-4133.
//@ std: c++20
//@ args: -Wno-parentheses
//@ expect: run
//@ exit: 0

// 1. Exact WP-4133 shape: out-of-line primary member class has member class
//    template `New`, explicit member class specialization has static int `New`.
template<int N> struct P { struct Regular; };
template<int N> struct P<N>::Regular { template<class U> struct New {}; };
template<> struct P<3>::Regular { static const int New = 10; };

// 2. Reverse direction: primary member class has static int `New`, explicit
//    member class specialization has member class/variable/function templates.
template<int N> struct Q { struct Regular; };
template<int N> struct Q<N>::Regular {
  static const int New = 10;
  static const int Val = 20;
  static const int Fn = 30;
};
template<> struct Q<3>::Regular {
  template<class U> struct New { static const int v = 5; };
  template<int K> static constexpr int Val = K * 2;
  template<int K> static int Fn(int x) { return K + x; }
};

// 3. Nested member class (`Mid::Regular`), both directions.
template<int N> struct Nest {
  struct Mid { struct Regular; };
};
template<int N> struct Nest<N>::Mid::Regular {
  template<class U> struct New {};
  static const int Rev = 4;
};
template<> struct Nest<3>::Mid::Regular {
  static const int New = 10;
  template<class U> struct Rev { static const int v = 9; };
};

// 4. Direct class template (no intermediate member class), both directions.
template<int N> struct Direct {
  template<class U> struct New {};
  static const int Rev = 1;
};
template<> struct Direct<3> {
  static const int New = 10;
  template<class U> struct Rev { static const int v = 13; };
};

// 5. Member class template explicit specialization, both directions.
template<int N> struct Outer {
  template<int M> struct X {
    template<class U> struct New {};
    static const int Rev = 2;
  };
};
template<> template<> struct Outer<1>::X<2> {
  static const int New = 10;
  template<class U> struct Rev { static const int v = 17; };
};

// 6. Type vs type-template disagreement in type-id / parameter contexts.
template<int N> struct TypeVsTmpl { struct Regular; };
template<int N> struct TypeVsTmpl<N>::Regular { template<class U> struct New {}; };
template<> struct TypeVsTmpl<3>::Regular { using New = int; };

int take_type(TypeVsTmpl<1 + 2>::Regular::New);
int take_type(int x) { return x + 1; }

int take_spec_tmpl(Q<1 + 2>::Regular::New<int>);
int take_spec_tmpl(Q<3>::Regular::New<int>) { return 42; }

int main() {
  int c0 = 0;
  int c1 = 1;

  // 1. Primary template, spec value: `(10 < 3) > 1` is false, `(10 < 20) > 0` is true.
  bool b1 = P<1 + 2>::Regular::New < 3 > c1;
  bool b2 = P<1 + 2>::Regular::New < 20 > c0;
  if (b1 || !b2) return 1;
  bool b3 = (P<1 + 2>::Regular::New < 20 > c0);
  if (!b3) return 2;
  bool b4(P<1 + 2>::Regular::New < 3 > c1);
  if (b4) return 3;
  if (sizeof(P<1 + 2>::Regular::New < 3 > c1) != sizeof(bool)) return 4;

  // 2. Primary value, spec templates.
  if (Q<1 + 2>::Regular::New<int>::v != 5) return 5;
  if (Q<1 + 2>::Regular::Val<7> != 14) return 6;
  if (Q<1 + 2>::Regular::Fn<4>(3) != 7) return 7;

  // 3. Nested member class.
  bool n1 = Nest<1 + 2>::Mid::Regular::New < 3 > c1;
  bool n2 = Nest<1 + 2>::Mid::Regular::New < 20 > c0;
  if (n1 || !n2) return 8;
  if (Nest<1 + 2>::Mid::Regular::Rev<int>::v != 9) return 9;

  // 4. Direct class template.
  bool d1 = Direct<1 + 2>::New < 3 > c1;
  bool d2 = Direct<1 + 2>::New < 20 > c0;
  if (d1 || !d2) return 10;
  if (Direct<1 + 2>::Rev<int>::v != 13) return 11;

  // 5. Member class template.
  bool m1 = Outer<0 + 1>::template X<1 + 1>::New < 3 > c1;
  bool m2 = Outer<0 + 1>::template X<1 + 1>::New < 20 > c0;
  if (m1 || !m2) return 12;
  if (Outer<0 + 1>::template X<1 + 1>::Rev<int>::v != 17) return 13;

  // 6. Type-id, parameter, and C-style cast contexts.
  if (take_type(9) != 10) return 14;
  if (take_spec_tmpl(Q<3>::Regular::New<int>{}) != 42) return 15;
  if ((TypeVsTmpl<1 + 2>::Regular::New)3.7 != 3) return 16;

  return 0;
}
