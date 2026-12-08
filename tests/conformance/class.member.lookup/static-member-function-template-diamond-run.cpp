// [class.member.lookup]/6: a static member function template found in multiple
// non-virtual base-class subobjects of the same type is not ambiguous, whether
// reached via qualified lookup, member access, unqualified lookup in a derived
// member, overloaded static member function templates, mixed with non-template
// static member functions, or through a class template diamond.
//@ expect: run

#include <cstdio>

struct A {
  template <class T>
  static constexpr int g(T x) {
    return static_cast<int>(x) + 10;
  }

  template <class T>
  static int ov(T x) {
    return static_cast<int>(x) + 100;
  }

  template <class T, class U>
  static int ov(T x, U y) {
    return static_cast<int>(x) * 10 + static_cast<int>(y);
  }

  template <int N>
  static int ov() {
    return N + 200;
  }

  static int mix(int x) { return x + 1000; }

  template <class T>
  static int mix(T x) {
    return static_cast<int>(x) + 2000;
  }
};

struct B1 : A {};
struct B2 : A {};

struct D : B1, B2 {
  int in_class() {
    return g(1) + g<long>(2) + ov(3) + ov(4, 5) + ov<6>() + mix(7) + mix(8.5);
  }

  template <class T>
  int in_class_tmpl(T x) {
    return g(x) + g<T>(x) + mix(x);
  }
};

struct C1 : B1, B2 {};
struct C2 : B1, B2 {};
struct Deep : C1, C2 {};

template <class U>
struct TA {
  template <class T>
  static int tg(T x) {
    return static_cast<int>(x) + static_cast<int>(sizeof(U)) * 10;
  }

  static int tmix(U x) { return static_cast<int>(x) + 300; }

  template <class T>
  static int tmix(T x) {
    return static_cast<int>(x) + 400;
  }
};

template <class U>
struct TB1 : TA<U> {};

template <class U>
struct TB2 : TA<U> {};

template <class U>
struct TD : TB1<U>, TB2<U> {
  int member_call(U u) {
    return this->tg(u) + this->template tg<int>(1) + this->tmix(u) +
           this->tmix(2.5);
  }
};

template <class U>
int dep_call(TD<U>& td, U u) {
  return TD<U>::tg(u) + TD<U>::template tg<int>(2) + td.tg(u) +
         td.template tg<int>(3) + (&td)->tg(u) + (&td)->template tg<int>(4) +
         TD<U>::tmix(u) + TD<U>::tmix(1.5) + td.tmix(u) +
         td.template tmix<U>(u);
}

static_assert(D::g(1) == 11);
static_assert(D::g<long>(2L) == 12);

int main() {
  D d;
  if (D::g(1) != 11) return 1;
  if (D::g<int>(1) != 11) return 2;
  if (D::g<long>(2L) != 12) return 3;
  if (d.g(1) != 11) return 4;
  if (d.g<int>(1) != 11) return 5;
  if ((&d)->g(1) != 11) return 6;
  if ((&d)->g<int>(2) != 12) return 7;

  int (*fp1)(int) = &D::g<int>;
  int (*fp2)(int) = &D::g;
  if (fp1(3) != 13 || fp2(4) != 14) return 8;

  if (D::ov(1) != 101) return 9;
  if (D::ov<long>(2L) != 102) return 10;
  if (D::ov(3, 4.5) != 34) return 11;
  if (D::ov<7>() != 207) return 12;
  if (d.ov(5) != 105) return 13;
  if (d.ov(6, 7) != 67) return 14;
  if (d.ov<8>() != 208) return 15;
  if ((&d)->ov(9, 1) != 91) return 16;

  if (D::mix(1) != 1001) return 17;
  if (D::mix(1.5) != 2001) return 18;
  if (D::mix<int>(1) != 2001) return 19;
  if (d.mix(2) != 1002) return 20;
  if (d.mix(2.5) != 2002) return 21;
  if (d.mix<int>(2) != 2002) return 22;
  if ((&d)->mix(3) != 1003) return 23;
  if ((&d)->mix<long>(3) != 2003) return 24;

  // 11 + 12 + 103 + 45 + 206 + 1007 + 2008 = 3392
  if (d.in_class() != 3392) return 25;
  // 13 + 13 + 1003 = 1029
  if (d.in_class_tmpl(3) != 1029) return 26;
  // 13 + 13 + 2003 = 2029
  if (d.in_class_tmpl(3.5) != 2029) return 27;

  Deep deep;
  if (Deep::g(4) != 14) return 28;
  if (deep.g<int>(5) != 15) return 29;
  if ((&deep)->mix(6) != 1006) return 30;

  TD<int> td;
  constexpr int i_off = static_cast<int>(sizeof(int)) * 10;
  if (TD<int>::tg(1) != 1 + i_off) return 31;
  if (TD<int>::tg<long>(2) != 2 + i_off) return 32;
  if (td.tg(3) != 3 + i_off) return 33;
  if (td.tg<short>(4) != 4 + i_off) return 34;
  if ((&td)->tg(5) != 5 + i_off) return 35;
  if (TD<int>::tmix(1) != 301) return 36;
  if (TD<int>::tmix(1.5) != 401) return 37;
  if (TD<int>::tmix<int>(1) != 401) return 38;
  // (6 + i_off) + (1 + i_off) + 306 + 402
  if (td.member_call(6) != 715 + 2 * i_off) return 39;
  // 3*(7 + i_off) + (2 + 3 + 4 + 3*i_off) + 307 + 401 + 307 + 407
  if (dep_call(td, 7) != 1452 + 6 * i_off) return 40;

  TD<char> tdc;
  constexpr int c_off = static_cast<int>(sizeof(char)) * 10;
  if (TD<char>::tg(1) != 1 + c_off) return 41;
  // 3*(2 + c_off) + (2 + 3 + 4 + 3*c_off) + 302 + 401 + 302 + 402
  if (dep_call(tdc, static_cast<char>(2)) != 1422 + 6 * c_off) return 42;

  std::printf("%d %d %d %d\n", D::g(1), d.in_class(), td.member_call(6),
              dep_call(tdc, static_cast<char>(2)));
  return 0;
}
