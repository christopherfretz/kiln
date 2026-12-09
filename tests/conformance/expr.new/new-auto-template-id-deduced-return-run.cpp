// [expr.new]/2, [dcl.spec.auto], [dcl.type.auto.deduct], [over.over]/3:
// `new auto`, `new auto*`, `new decltype(auto)`, `new const auto`, and
// `new auto S::*` deduce late from a deferred function template-id whose sole
// early specialization has an undeduced placeholder return type, for both
// parenthesized and direct-list initializers, with and without `&`, in
// single-template, overloaded, member, and template-instantiation contexts.
//@ expect: run
//@ stdout: 1111111111111111111111111111
extern "C" int printf(const char*, ...);

template<int N> struct Tag {};
template<class T> concept Any = true;

static int g_ref = 1;

template<class T> constexpr auto h(T) { return 1; }
template<class T> constexpr decltype(auto) dh(T) { return 1; }
template<class T> constexpr auto& rh(T) { return g_ref; }

namespace Ovl {
template<class T> constexpr auto f(T) { return 1; }
template<class T, class U> constexpr auto f(T, U) { return 2; }
}  // namespace Ovl

struct S {
  template<class T> static constexpr auto sf(T) { return 1; }
  template<class T> constexpr auto mf(T) const { return 1; }
};

template<class T>
int tmpl_new() {
  auto p1 = new auto(&h<T>);
  auto p2 = new auto{&h<T>};
  auto p3 = new auto*(&h<T>);
  auto p4 = new decltype(auto)(&h<T>);
  auto p5 = new auto(h<T>);
  int sum = (*p1)({}) + (*p2)({}) + (*p3)({}) + (*p4)({}) + (*p5)({});
  delete p1;
  delete p2;
  delete p3;
  delete p4;
  delete p5;
  return sum;
}

int main() {
  // Each allocation uses a distinct Tag<N> so h<Tag<N>> still has an undeduced
  // placeholder return type when `new` deduces its allocated type.
  auto n1 = new auto(&h<Tag<1>>);
  auto n2 = new auto{&h<Tag<2>>};
  auto n3 = new auto*(&h<Tag<3>>);
  auto n4 = new auto*{&h<Tag<4>>};
  auto n5 = new decltype(auto)(&h<Tag<5>>);
  auto n6 = new decltype(auto){&h<Tag<6>>};
  auto n7 = new const auto(&h<Tag<7>>);
  auto n8 = new const auto{&h<Tag<8>>};
  auto n9 = new auto(h<Tag<9>>);
  auto n10 = new auto{h<Tag<10>>};
  auto n11 = new auto*(h<Tag<11>>);
  auto n12 = new auto(&Ovl::f<Tag<12>>);
  auto n13 = new auto*(&Ovl::f<Tag<13>>);
  auto n14 = new decltype(auto)(&Ovl::f<Tag<14>>);
  auto n15 = new auto(&S::sf<Tag<15>>);
  auto n16 = new auto(&S::mf<Tag<16>>);
  auto n17 = new auto S::*(&S::mf<Tag<17>>);
  auto n18 = new decltype(auto)(&S::mf<Tag<18>>);
  auto n19 = new auto(&dh<Tag<19>>);
  auto n20 = new auto(&rh<Tag<20>>);
  auto n21 = new auto((&h<Tag<21>>));
  auto n22 = new auto((h<Tag<22>>));
  auto n23 = new auto* const(&h<Tag<23>>);
  auto n24 = new Any auto(&h<Tag<24>>);
  S s_obj{};
  auto n25 = new auto(s_obj.sf<Tag<25>>);
  auto n26 = new auto*(s_obj.sf<Tag<26>>);

  static_assert(__is_same(decltype(n1), int (**)(Tag<1>)));
  static_assert(__is_same(decltype(n2), int (**)(Tag<2>)));
  static_assert(__is_same(decltype(n3), int (**)(Tag<3>)));
  static_assert(__is_same(decltype(n4), int (**)(Tag<4>)));
  static_assert(__is_same(decltype(n5), int (**)(Tag<5>)));
  static_assert(__is_same(decltype(n6), int (**)(Tag<6>)));
  static_assert(__is_same(decltype(n7), int (*const*)(Tag<7>)));
  static_assert(__is_same(decltype(n8), int (*const*)(Tag<8>)));
  static_assert(__is_same(decltype(n9), int (**)(Tag<9>)));
  static_assert(__is_same(decltype(n10), int (**)(Tag<10>)));
  static_assert(__is_same(decltype(n11), int (**)(Tag<11>)));
  static_assert(__is_same(decltype(n12), int (**)(Tag<12>)));
  static_assert(__is_same(decltype(n13), int (**)(Tag<13>)));
  static_assert(__is_same(decltype(n14), int (**)(Tag<14>)));
  static_assert(__is_same(decltype(n15), int (**)(Tag<15>)));
  static_assert(__is_same(decltype(n16), int (S::**)(Tag<16>) const));
  static_assert(__is_same(decltype(n17), int (S::**)(Tag<17>) const));
  static_assert(__is_same(decltype(n18), int (S::**)(Tag<18>) const));
  static_assert(__is_same(decltype(n19), int (**)(Tag<19>)));
  static_assert(__is_same(decltype(n20), int& (**)(Tag<20>)));
  static_assert(__is_same(decltype(n21), int (**)(Tag<21>)));
  static_assert(__is_same(decltype(n22), int (**)(Tag<22>)));
  static_assert(__is_same(decltype(n23), int (*const*)(Tag<23>)));
  static_assert(__is_same(decltype(n24), int (**)(Tag<24>)));
  static_assert(__is_same(decltype(n25), int (**)(Tag<25>)));
  static_assert(__is_same(decltype(n26), int (**)(Tag<26>)));

  int tsum = tmpl_new<Tag<27>>();
  printf("%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d%d\n",
         (*n1)({}),
         (*n2)({}),
         (*n3)({}),
         (*n4)({}),
         (*n5)({}),
         (*n6)({}),
         (*n7)({}),
         (*n8)({}),
         (*n9)({}),
         (*n10)({}),
         (*n11)({}),
         (*n12)({}),
         (*n13)({}),
         (*n14)({}),
         (*n15)({}),
         (s_obj.**n16)({}),
         (s_obj.**n17)({}),
         (s_obj.**n18)({}),
         (*n19)({}),
         (*n20)({}),
         (*n21)({}),
         (*n22)({}),
         (*n23)({}),
         (*n24)({}),
         (*n25)({}),
         (*n26)({}),
         tsum == 5 ? 1 : 0,
         1);

  delete n1;
  delete n2;
  delete n3;
  delete n4;
  delete n5;
  delete n6;
  delete n7;
  delete n8;
  delete n9;
  delete n10;
  delete n11;
  delete n12;
  delete n13;
  delete n14;
  delete n15;
  delete n16;
  delete n17;
  delete n18;
  delete n19;
  delete n20;
  delete n21;
  delete n22;
  delete n23;
  delete n24;
  delete n25;
  delete n26;
}
