// [expr.new]/1, [temp.expl.spec]/1: disambiguation of `new ( ... )` between
// parenthesized new-type-id and placement-new arguments when primary templates
// and explicit specializations disagree on whether a member is a type, value,
// or template, and for `decltype(e)::name` qualifiers.
// WP-4196.
//@ std: c++20
//@ expect: run
//@ exit: 0

using size_t = decltype(sizeof(0));

alignas(16) static unsigned char buf[64];
static int last_tag = 0;

struct PlacementTag {
  int v;
  PlacementTag(int x) : v(x) {}
};

void* operator new(size_t, int tag) {
  last_tag = tag;
  return buf;
}

void* operator new(size_t, PlacementTag tag) {
  last_tag = tag.v;
  return buf;
}

// 1. Member class specialization: primary value, spec type.
template<int N> struct OType { struct Regular; };
template<int N> struct OType<N>::Regular { static const int name = 11; };
template<> struct OType<2>::Regular { using name = int; };

// 2. Member class specialization: primary type, spec value.
template<int N> struct OVal { struct Regular; };
template<int N> struct OVal<N>::Regular { using name = int; };
template<> struct OVal<2>::Regular { static const int name = 22; };

// 3. Member class specialization: primary value, spec class template.
template<int N> struct OTmpl { struct Regular; };
template<int N> struct OTmpl<N>::Regular { static const int New = 1; };
template<> struct OTmpl<3>::Regular {
  template<class U> struct New {
    U x;
    New(U v) : x(v) {}
  };
};

// 4. Direct class template: primary value, spec type (and vice versa).
template<int N> struct Direct { static const int name = 33; using rev = int; };
template<> struct Direct<2> { using name = int; static const int rev = 44; };

// 5. `decltype(e)::name` as value placement vs functional-cast placement vs type.
struct HasVal { static const int name = 55; };
struct HasCtor {
  struct T {
    int v;
    T(int x) : v(x) {}
    operator PlacementTag() const { return PlacementTag(v); }
  };
};
struct HasType { using name = int; };

int main() {
  // 1a. `new (OType<1+1>::Regular::name)(6)` -> parenthesized type-id `int`, init `6`.
  int* p1 = new (OType<1 + 1>::Regular::name)(6);
  if (*p1 != 6) return 1;
  delete p1;

  // 1b. Pointer and const-qualified parenthesized type-id.
  int** p2 = new (OType<1 + 1>::Regular::name*)(nullptr);
  if (*p2 != nullptr) return 2;
  delete p2;

  const int* p3 = new (const OType<1 + 1>::Regular::name)(7);
  if (*p3 != 7) return 3;
  delete p3;

  // 1c. Functional cast with arithmetic inside placement-new.
  last_tag = 0;
  int* p4 = new (OType<1 + 1>::Regular::name(10) + 5) int(12);
  if (last_tag != 15 || *p4 != 12) return 4;

  // 2a. `new (OVal<1+1>::Regular::name) int(6)` -> placement-new with tag 22.
  last_tag = 0;
  int* p5 = new (OVal<1 + 1>::Regular::name) int(6);
  if (last_tag != 22 || *p5 != 6) return 5;

  // 2b. Placement-new followed by parenthesized type-id `(int)(8)`.
  last_tag = 0;
  int* p6 = new (OVal<1 + 1>::Regular::name) (int)(8);
  if (last_tag != 22 || *p6 != 8) return 6;

  // 2c. Placement-new with functional cast argument `PlacementTag(OVal<1+1>::Regular::name)`
  //     vs function-pointer parenthesized type-id `PlacementTag (*)(OType<1+1>::Regular::name)`.
  last_tag = 0;
  int* p7 = new (PlacementTag(OVal<1 + 1>::Regular::name)) int(9);
  if (last_tag != 22 || *p7 != 9) return 7;

  auto* p8 = new (PlacementTag (*)(OType<1 + 1>::Regular::name))(nullptr);
  if (*p8 != nullptr) return 8;
  delete p8;

  // 3. Template-id inside parenthesized new-type-id.
  auto* p9 = new (OTmpl<1 + 2>::Regular::New<int>)(19);
  if (p9->x != 19) return 9;
  delete p9;

  // 4. Direct class template, both directions.
  int* p10 = new (Direct<1 + 1>::name)(23);
  if (*p10 != 23) return 10;
  delete p10;

  last_tag = 0;
  int* p11 = new (Direct<1 + 1>::rev) int(24);
  if (last_tag != 44 || *p11 != 24) return 11;

  // 5. `decltype(e)::name` as value placement, functional-cast placement, and type-id.
  HasVal hv;
  last_tag = 0;
  int* p12 = new (decltype(hv)::name) int(25);
  if (last_tag != 55 || *p12 != 25) return 12;

  HasCtor hc;
  last_tag = 0;
  int* p13 = new (PlacementTag(decltype(hc)::T(66))) int(26);
  if (last_tag != 66 || *p13 != 26) return 13;

  HasType ht;
  int* p14 = new (decltype(ht)::name)(27);
  if (*p14 != 27) return 14;
  delete p14;

  // 6. Placement-new with functional cast whose operand starts with `*`, `(`,
  //    or `&` (`new (Arena(*pb)) int(3)`, `new (Arena((int)b)) int(14)`), and
  //    parenthesized abstract declarator type-ids with `(*)`.
  int tag_val = 71;
  int* ptag = &tag_val;
  last_tag = 0;
  int* p15 = new (PlacementTag(*ptag)) int(28);
  if (last_tag != 71 || *p15 != 28) return 15;

  double dbl = 72.5;
  last_tag = 0;
  int* p16 = new (PlacementTag((int)dbl)) int(29);
  if (last_tag != 72 || *p16 != 29) return 16;

  last_tag = 0;
  int* p17 = new (PlacementTag(&tag_val != nullptr ? 73 : 0)) int(30);
  if (last_tag != 73 || *p17 != 30) return 17;

  int (**p18)[2] = new (int (*)[2])(nullptr);
  if (*p18 != nullptr) return 18;
  delete p18;

  return 0;
}
