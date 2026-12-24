// [over.match.class.deduct]/3 with [temp.constr.decl]/3: a
// requires-expression over a constructor parameter in the clause of a member
// class template's constructor, not satisfied for `Z`, so the written guide
// is chosen through the alias template as without it.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang 19 and 22 choose the constructor's guide through the alias template
struct Y { char c[1]; void f() const; };
struct Z { char c[2]; };
template <class A, class B> constexpr bool same = false;
template <class A> constexpr bool same<A, A> = true;

template <class O> struct Chosen {
  template <class T> struct G {
    G(T a, int) requires(requires { a.f(); }) {}
    G(...) {}
  };
  template <class T> G(T, long) -> G<char[7]>;
  template <class Q> using A = G<Q>;
};

int main() {
  Chosen<char>::G a(Z{}, 1);
  static_assert(same<decltype(a), Chosen<char>::G<char[7]>>);
  Chosen<char>::A a2(Z{}, 1);
  static_assert(same<decltype(a2), Chosen<char>::G<char[7]>>);
}
