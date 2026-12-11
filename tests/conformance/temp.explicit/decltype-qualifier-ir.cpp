// [temp.explicit]/3, [expr.prim.id.qual]/1 (WP-4917): explicit instantiation
// definitions and `extern template` declarations of member class templates,
// member classes of class template specializations, and member unions through
// a `decltype(...)` nested-name-specifier emit `weak_odr` definitions on
// explicit instantiation definitions and suppress emission (`declare`) on
// `extern template` declarations, matching clang.
//@ expect: ir
//@ std: c++20

struct A {
  template <class T> struct B { int f() { return 42; } };
  template <class T> union U { T x; int h() { return 9; } };
};

template <class T> struct Outer {
  struct Inner {
    int k() { return 3; }
    template <class U> struct Deep { int d() { return 11; } };
  };
  template <class U> struct Sub { int m() { return 5; } };
};

A a;
Outer<int> o1;
Outer<long> o2;
Outer<short> get_o();

template struct decltype(a)::B<int>;
template class decltype(a)::B<short>;
template struct decltype(a)::template B<unsigned>;
extern template struct decltype(a)::B<long>;
extern template struct decltype(a)::B<char>;
template struct decltype(a)::B<char>;
template union decltype(a)::U<int>;

template struct decltype(o1)::Inner;
extern template struct decltype(o2)::Inner;
template struct decltype(o1)::Sub<double>;
extern template struct decltype(o2)::Sub<double>;
template struct decltype(o1)::Inner::Deep<int>;
template struct decltype(get_o())::Inner::template Deep<double>;

int use_externs(A::B<long> &b, Outer<long>::Inner &i, Outer<long>::Sub<double> &s) {
  return b.f() + i.k() + s.m();
}
