// [temp.expl.spec], [over.literal], [temp.names]/5:
// runtime verification that explicit specializations (and unspecialized
// out-of-line definitions) of constructors/destructors/conversion operators
// after `template` in a nested-name-specifier, and explicit specializations of
// literal operator templates (raw `char...`, spaced, inline-namespace, C++20
// class-type NTTP, overloaded, and explicit instantiations), actually execute
// the specialized definitions.
//@ expect: run
//@ args: -std=c++20 -Wno-template-in-declaration-name -Wno-extra-qualification -Wno-deprecated-literal-operator

static int log_sum = 0;

template <class T>
struct A {
  template <class U>
  struct Inner {
    int val = 0;
    Inner() {
      val = 1;
      log_sum += 1;
    }
    ~Inner() { log_sum += 2; }
    template <class V>
    Inner(V) {
      val = 3;
      log_sum += 3;
    }
    operator int() { return val + 100; }
  };
};

template <>
template <>
A<int>::template Inner<int>::Inner() {
  val = 10;
  log_sum += 10;
}
template <>
template <>
A<int>::template Inner<int>::~Inner() {
  log_sum += 20;
}
template <>
template <>
template <>
A<int>::template Inner<int>::Inner(long) {
  val = 30;
  log_sum += 30;
}
template <>
template <>
A<int>::template Inner<int>::operator int() {
  return val + 1000;
}

template <class T>
struct B {
  template <class U>
  struct Inner {
    int val = 0;
    Inner();
    ~Inner();
    operator int();
  };
};
template <class T>
template <class U>
B<T>::template Inner<U>::Inner() {
  val = 7;
  log_sum += 7;
}
template <class T>
template <class U>
B<T>::template Inner<U>::~Inner() {
  log_sum += 8;
}
template <class T>
template <class U>
B<T>::template Inner<U>::operator int() {
  return val + 50;
}

namespace N {
template <char...>
int operator""_x() {
  return 100;
}
template <char...>
int operator"" _y() {
  return 200;
}
} // namespace N

template <>
int N::operator""_x<'1'>() {
  return 11;
}
template <>
int N::template operator""_x<'2'>() {
  return 22;
}
template <>
int N::operator"" _y<'1'>() {
  return 33;
}
template <>
int N::template operator"" _y<'2'>() {
  return 44;
}

template <char...>
int operator""_g() {
  return 300;
}
template <>
int operator""_g<'3'>() {
  return 55;
}
template <>
int ::operator""_g<'4'>() {
  return 66;
}

inline namespace Inl {
template <char...>
int operator""_inl() {
  return 400;
}
} // namespace Inl
template <>
int operator""_inl<'7'>() {
  return 77;
}

struct Str {
  char data[4];
  constexpr Str(const char (&s)[3]) : data{s[0], s[1], s[2], 0} {}
};
template <Str S>
int operator""_s() {
  return 500;
}
template <>
int operator""_s<Str{"ab"}>() {
  return 88;
}

namespace M {
template <Str S>
int operator""_ms() {
  return 600;
}
} // namespace M
template <>
int M::operator""_ms<Str{"cd"}>() {
  return 99;
}
template <>
int M::template operator""_ms<Str{"ef"}>() {
  return 111;
}

namespace Ov {
template <char...>
int operator""_ov() {
  return 1;
}
template <Str S>
int operator""_ov() {
  return 2;
}
} // namespace Ov
template <>
int Ov::operator""_ov<'1'>() {
  return 121;
}
template <>
int Ov::template operator""_ov<'2'>() {
  return 122;
}
template <>
int Ov::operator""_ov<Str{"ab"}>() {
  return 123;
}
template <>
int Ov::template operator""_ov<Str{"cd"}>() {
  return 124;
}

namespace E {
template <char...>
int operator""_e() {
  return 700;
}
} // namespace E
template int E::operator""_e<'5'>();
template int E::template operator""_e<'6'>();

int main() {
  using namespace N;
  using namespace M;
  using namespace Ov;
  using namespace E;

  {
    A<int>::Inner<int> a1;
    if (a1.val != 10) return 1;
    if (int(a1) != 1010) return 2;
    A<int>::Inner<int> a2(1L);
    if (a2.val != 30) return 3;
    A<int>::Inner<double> a3;
    if (a3.val != 1) return 4;
    if (int(a3) != 101) return 5;
  }
  // 10 + 30 + 1 + 2 + 20 + 20 = 83
  if (log_sum != 83) return 6;

  {
    B<int>::Inner<char> b;
    if (b.val != 7) return 7;
    if (int(b) != 57) return 8;
  }
  // 83 + 7 + 8 = 98
  if (log_sum != 98) return 9;

  if (1_x != 11) return 10;
  if (2_x != 22) return 11;
  if (9_x != 100) return 12;
  if (1_y != 33) return 13;
  if (2_y != 44) return 14;
  if (9_y != 200) return 15;
  if (3_g != 55) return 16;
  if (4_g != 66) return 17;
  if (9_g != 300) return 18;
  if (7_inl != 77) return 19;
  if (8_inl != 400) return 20;
  if ("ab"_s != 88) return 21;
  if ("zz"_s != 500) return 22;
  if ("cd"_ms != 99) return 23;
  if ("ef"_ms != 111) return 24;
  if ("zz"_ms != 600) return 25;
  if (1_ov != 121) return 26;
  if (2_ov != 122) return 27;
  if (9_ov != 1) return 28;
  if ("ab"_ov != 123) return 29;
  if ("cd"_ov != 124) return 30;
  if ("zz"_ov != 2) return 31;
  if (5_e != 700) return 32;
  if (6_e != 700) return 33;

  return 0;
}
