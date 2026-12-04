// Mangling differential (WP-4356): class NTTP values with `const` array
// members strip cv-qualifiers from the array element type recursively (and
// share substitution entries with the corresponding unqualified array type),
// matching clang 19 and clang 22 (`tl1AtlA2_iLi1ELi2EEE`).
struct A {
  const int a[2];
};
struct B {
  const int a[2][2];
};
struct D {
  const char s[3];
};
struct Both {
  const int a[2];
  int b[2];
};
struct Both2 {
  int b[2];
  const int a[2];
};
struct Both3 {
  const int a[2][2];
  int b[2];
};
struct PtrArr {
  const int *const a[2];
  const int *b[2];
};
struct Inner {
  const int a[2];
};
struct ConstWrap {
  const Inner in[2];
};
using CA = const int[2];
struct TypedefArr {
  CA a;
};

template <A x> int fa() { return 0; }
template <A x> const A *addr_a() { return &x; }
template <B x> int fb() { return 0; }
template <D x> int fd() { return 0; }
template <Both x> int f1() { return 0; }
template <Both2 x> int f2() { return 0; }
template <Both3 x> int f3() { return 0; }
template <PtrArr x> int f4() { return 0; }
template <ConstWrap x> int fw() { return 0; }
template <TypedefArr x> int ft() { return 0; }
template <auto x> int fauto() { return 0; }

int g = 0;

int use() {
  return fa<A{{1, 2}}>() + (addr_a<A{{1, 2}}>() != nullptr) + fb<B{{{1, 2}, {3, 4}}}>() +
         fd<D{"ab"}>() + f1<Both{{1, 2}, {3, 4}}>() + f2<Both2{{1, 2}, {3, 4}}>() +
         f3<Both3{{{1, 2}, {3, 4}}, {5, 6}}>() + f4<PtrArr{{&g, nullptr}, {&g, nullptr}}>() +
         fw<ConstWrap{{{{1, 2}}, {{3, 4}}}}>() + ft<TypedefArr{{1, 2}}>() + fauto<A{{1, 2}}>() +
         fauto<B{{{1, 2}, {3, 4}}}>();
}
