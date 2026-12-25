//@ expect: run
//@ std: c++20
// WP-6004: [temp.inst]/7: a variable template specialization whose type comes
// from its initializer ([dcl.spec.auto.general]/11) is not defined either
// where no use needs the definition: the type needs the initializer, not the
// variable. Only what a function uses is started, once.
#include <typeinfo>
int started[32], count;
int e(int i) { return ++started[i], ++count, i; }
struct D { int id; D(int i) : id(e(i)) {} ~D() {} };
template <class T, class U> inline constexpr bool same = false;
template <class T> inline constexpr bool same<T, T> = true;

template <int I> auto plain = e(I);
template <int I> inline auto inl = e(I);
template <int I> static auto internal = e(I);
template <int I> const auto constant = e(I);
template <int I> inline decltype(auto) dauto = e(I);
template <int I> inline const auto &ref = e(I);
template <int I> inline auto *ptr = new int(e(I));
template <int I> inline auto object = D(I);
template <int I> [[gnu::used]] inline auto kept = e(I);
template <int I> [[gnu::used, gnu::retain]] auto retained = e(I);
template <int I> inline auto capture = [i = e(I)] { return i; };
template <class T> concept Int = same<T, int>;
template <int I> inline Int auto constrained = e(I);
template <int I> thread_local auto tls = e(I);
struct M { template <int I> static inline auto in = e(I); };
template <class T> struct C {
  static inline auto member = e(31);
};

// `<0>` is only named. Unevaluated operands:
using Y = decltype(plain<0>);
static_assert(same<Y, int> && same<decltype((inl<0>)), int &> && sizeof(internal<0>) == sizeof(int));
static_assert(same<decltype(constant<0>), const int> && same<decltype(ref<0>), const int &>);
static_assert(!noexcept(dauto<0> / e(0)) && same<decltype(*ptr<0>), int &> && sizeof(object<0>) == sizeof(int));
static_assert(same<decltype(kept<0>), int> && sizeof(capture<0>) == sizeof(int) && alignof(decltype(constrained<0>)));
static_assert(same<decltype(tls<0>), int> && same<decltype(M::in<0>), int>);
static_assert(same<decltype(C<int>::member), int>);
static_assert(same<decltype(retained<0>), int>);
bool type = typeid(decltype(plain<0>)) == typeid(int);
bool named = requires { inl<0> + kept<0>; object<0>.id; };
template <class T> concept Names = requires(T t) { t + inl<0>; constant<0> + t; };
static_assert(Names<int> && !Names<D>);
template <class T, class = decltype(T() + plain<0>)> char sfinae(T);
static_assert(sizeof(sfinae(1)) == 1);
// A template that is never instantiated:
template <class T> int never(T t) { return inl<0> + capture<0>() + t; }
// A default argument and a default member initializer nobody uses:
int unused(int = plain<0> + M::in<0>) { return 0; }
struct Aggregate { int i = internal<0>; const void *p = &object<0>; } aggregate{1, nullptr};
// Discarded statements:
template <class T> int discards(T t) {
  if constexpr (sizeof(T) == 1)
    return inl<0> + kept<0> + object<0>.id;
  else
    return t;
}

// `<1>` to `<14>` are used, named before or after it.
using Before = decltype(plain<1> + inl<2>);
int u1() { return plain<1>; }
inline int u2() { return inl<2>; }
int u3() { return internal<3> + constant<4>; }
template <class T> int u4(T) { return dauto<5> + ref<6>; }
int c4() { return u4(1); }
const void *u5() { return &ptr<7>; }
int u6() { return object<8>.id + kept<9>; }
int u7() { return capture<10>() + constrained<11>; }
int u8() { return M::in<12>; }
using After = decltype(capture<10>() + M::in<12>);
int u9() { return tls<13>; }
int u10() { return retained<14>; }

// An explicit specialization and an explicit instantiation are definitions.
template <> auto plain<20> = e(20);
template int inl<21>;

int main() {
  if (count != 15 || started[20] != 1 || started[21] != 1) return 1;
  int sum = u1() + u2() + u3() + *ptr<7> + u6() + u7() + u8();
  if (sum != 1 + 2 + 7 + 7 + 17 + 21 + 12) return 2;
  if (u10() != 14 || u9() != 13 || count != 16) return 3;
  for (int i = 1; i <= 14; ++i)
    if (started[i] != 1) return 10 + i;
  return named && type && c4() == 11 && discards(1) && unused(0) == 0 && aggregate.i == 1 && u5() ? 0 : 4;
}
