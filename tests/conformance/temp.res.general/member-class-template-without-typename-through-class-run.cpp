// [temp.dep.type]/6: a member class template named through a dependent class
// without `typename`. A local class of a templated entity outside its own
// definition and a dependent base are unknown specializations, also where
// the class that declares `R` has known arguments (`M<Y>`), so the constrained
// `R` is no type and the first branch is discarded. Through the class itself,
// and through a class or base with known arguments, it is a type.
//@ std: c++20
//@ expect: run
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class O> struct M {
  template <class T> requires(sizeof(O) == 1) struct R { R(T) {} };
};
template <class> using Always = Y;
#define IS_TYPE(...) if constexpr (requires { __VA_ARGS__; }) return 1; else return 2

template <class Q> int local() {
  struct L : M<Y> {};
  IS_TYPE(L::R(Z{}));
}
template <class Q> int local_twice() {
  struct B : M<Y> {};
  struct L : B {};
  IS_TYPE(L::R(Z{}));
}
template <class Q> int local_alias() {
  struct L { using B = M<Y>; };
  IS_TYPE(L::B::R(Z{}));
}
template <class Q> int alias_of_alias() {
  struct L { using B = M<Y>; };
  using T = typename L::B;
  using U = T;
  IS_TYPE(U::R(Z{}));
}
template <class Q> int alias_of_local() {
  struct L : M<Y> {};
  using T = L;
  IS_TYPE(T::R(Z{}));
}
template <class Q> int known() {
  struct L {};
  using B = M<Y>;
  if constexpr (!requires { M<Always<L>>::R(Z{}); }) return 3;
  IS_TYPE(B::R(Z{}));
}
template <class Q> int inside() {
  struct L : M<Y> { int h() { IS_TYPE(L::R(Z{})); } };
  return L().h();
}
template <class Q> int inside_twice() {
  struct B : M<Y> {};
  struct L : B { int h() { IS_TYPE(L::R(Z{})); } };
  return L().h();
}
template <class Q> int inside_using() {
  struct B : M<Y> {};
  struct L : B {
    using B::R;
    int h() { IS_TYPE(L::R(Z{})); }
    int unqualified() { IS_TYPE(R(Z{})); }
  };
  return L().h() + L().unqualified();
}
template <class O> struct C {
  struct B : M<Y> { using T = M<Y>; };
  struct D : B {
    int inherited() { IS_TYPE(D::R(Z{})); }
    int alias() { IS_TYPE(D::T::R(Z{})); }
  };
  struct E : M<Y> { int h() { IS_TYPE(E::R(Z{})); } };
  int sibling() { IS_TYPE(B::R(Z{})); }
  int local() {
    struct L : M<Y> {};
    IS_TYPE(L::R(Z{}));
  }
};
struct S : M<Y> {};
template <class Q> int no_template() { IS_TYPE(S::R(Z{})); }

int main() {
  auto generic = [](auto) {
    struct L : M<Y> {};
    IS_TYPE(L::R(Z{}));
  };
  if (local<Z>() != 2 || local_twice<Z>() != 2 || generic(Z{}) != 2) return 1;
  if (local_alias<Z>() != 2 || alias_of_alias<Z>() != 2 || alias_of_local<Z>() != 2) return 2;
  if (inside_twice<Z>() != 2 || inside_using<Z>() != 4) return 3;
  if (C<Z>::D().inherited() != 2 || C<Z>::D().alias() != 2) return 4;
  if (C<Z>().sibling() != 2 || C<Z>().local() != 2) return 5;
  if (known<Z>() != 1 || inside<Z>() != 1 || C<Z>::E().h() != 1 || no_template<Z>() != 1) return 6;
  return 0;
}
