// [temp.dep.constexpr]/5, [temp.arg.nontype] (WP-5147): a subobject of a
// function template's local static, bound to a reference parameter
// (`R<arr[1]>`, `R<st.b>`) or named by a pointer argument (`X<&arr[1]>`,
// `X<&st.b>`), is each specialization's own subobject, as is a subobject of
// a class template's static data member (`R<sm.a>`). clang 19 and 22, and
// GCC 16, give every specialization one type `R<arr[1]>` naming the
// template definition's object (the identity assertions fail).
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ oracle: none
//@ xfail(clang): one type for every specialization of a reference to a subobject
//@ xfail(gcc): one type for every specialization of a reference to a subobject
//@ stdout: 1 1 1 1 1 1 1
#include <cstdio>
struct S { int a, b; };
template <int *P> struct X { static int *get() { return P; } };
template <int &P> struct R { static int *get() { return &P; } };
template <class T> int *k1() { static int arr[2]; return X<&arr[1]>::get(); }
template <class T> int *k2() { static S st; return X<&st.b>::get(); }
template <class T> int *k3() { static int arr[2]; return R<arr[1]>::get(); }
template <class T> int *k4() { static S st; return R<st.b>::get(); }
template <class T> auto ty() { static int arr[2]; return R<arr[1]>{}; }
template <class T> struct C {
  static S sm;
  static int *b() { return R<sm.a>::get(); }
  using B = R<sm.b>;
};
template <class T> S C<T>::sm;

static_assert(!__is_same(decltype(ty<int>()), decltype(ty<long>())));
static_assert(__is_same(decltype(ty<int>()), decltype(ty<int>())));
static_assert(!__is_same(C<int>::B, C<long>::B));
static_assert(__is_same(C<int>::B, R<C<int>::sm.b>));

int main() {
  std::printf("%d %d %d %d %d %d %d\n", k1<int>() != k1<long>(), k2<int>() != k2<long>(),
              k3<int>() != k3<long>(), k4<int>() != k4<long>(), C<int>::b() == &C<int>::sm.a,
              C<long>::b() == &C<long>::sm.a, k3<int>() == k3<int>());
}
