// [temp.param]/6, [temp.over.link]/6: top-level cv-qualifiers on a non-type
// template parameter's type are ignored when determining its type, across
// class, function, variable, alias, friend, and partial specialization heads.
//@ std: c++20

// Class templates: const, volatile, const volatile, reversed order, pointers, aliases.
template <int> struct X;
template <const int k> struct X;
template <volatile int k> struct X;
template <const volatile int k> struct X {
  static constexpr int value = k;
  static_assert(__is_same(decltype(k), int));
};
static_assert(X<4>::value == 4);

template <const int k> struct XRev;
template <int k> struct XRev { static constexpr int value = k; };
static_assert(XRev<5>::value == 5);

using CI = const int;
template <int> struct XAlias;
template <CI k> struct XAlias {
  static constexpr int value = k;
  static_assert(__is_same(decltype(k), int));
};
static_assert(XAlias<6>::value == 6);

template <int*> struct XPtr;
template <int* const p> struct XPtr {
  static_assert(__is_same(decltype(p), int*));
};
template <int a[3]> struct XPtr;
int g_arr[3] = {1, 2, 3};
XPtr<g_arr> xptr;

template <void (*)(int)> struct XFn;
template <void (*const f)(int)> struct XFn;
template <void f(int)> struct XFn {};
void sample_fn(int) {}
XFn<&sample_fn> xfn;

// Dependent parameter type and placeholder auto.
template <class T, T v> struct XDep;
template <class T, const T v> struct XDep {
  static constexpr T value = v;
  static_assert(__is_same(decltype(v), T));
};
static_assert(XDep<int, 9>::value == 9);

template <auto> struct XAuto;
template <const auto k> struct XAuto {
  static constexpr auto value = k;
  static_assert(__is_same(decltype(k), int));
};
static_assert(XAuto<11>::value == 11);

// Template template parameter head.
template <template <int> class C> struct XTT;
template <template <const int> class C> struct XTT {
  static constexpr int value = C<3>::value;
};
static_assert(XTT<X>::value == 3);

// Function templates (verify redeclaration, not ambiguous overload).
template <int> constexpr int fn();
template <const int k> constexpr int fn();
template <volatile int k> constexpr int fn() { return k + 1; }
static_assert(fn<7>() == 8);

// Variable templates.
template <int> extern const int var_t;
template <const int k> constexpr int var_t = k * 2;
static_assert(var_t<6> == 12);

// Alias templates.
template <int N> struct Box { static constexpr int value = N; };
template <int N> using Alias = Box<N>;
template <const int N> using Alias = Box<N>;
static_assert(Alias<13>::value == 13);

// Friend class template heads (unqualified, qualified, dependent decltype(K), dependent T).
constexpr int K = 1;
template <class> struct FriendDecltype {
  template <decltype(K) k> friend struct X;
};
FriendDecltype<int> fd;

namespace N {
template <int> struct NX;
template <int> constexpr int nf();
} // namespace N

struct FriendPlain {
  template <const int k> friend struct X;
  template <const int k> friend struct N::NX;
  template <const int k> friend constexpr int fn();
  template <const int k> friend constexpr int N::nf();
};

template <class T> struct FriendSubstConst {
  template <T v> friend struct X;
  template <const T v> friend struct N::NX;
};
FriendSubstConst<const int> fsc1;
FriendSubstConst<int> fsc2;

// Class template partial specialization.
template <class T, int N> struct Partial;
template <class T, int N> struct Partial<T*, N>;
template <class T, const int N> struct Partial<T*, N> {
  static constexpr int value = N;
};
static_assert(Partial<int*, 15>::value == 15);

// Variable template partial specialization.
template <class T, int N> constexpr int partial_v = 0;
template <class T, int N> extern const int partial_v<T*, N>;
template <class T, const int N> constexpr int partial_v<T*, N> = N + 10;
static_assert(partial_v<int*, 5> == 15);
