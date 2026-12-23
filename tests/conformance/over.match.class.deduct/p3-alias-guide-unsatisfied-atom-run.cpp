// [over.match.class.deduct]/3, [temp.constr.atomic]/3: an atomic constraint
// that the enclosing argument makes invalid is not satisfied; it does not
// remove an alias template's guide, which the other operand of `||` may
// still make viable. Each digit is 1 where the guide is viable.
//@ std: c++20
//@ expect: run
//@ skip(clang): clang substitutes the enclosing argument when it forms the alias template's guide, "no member named 'nope' in 'Z'"
struct Y { static constexpr bool v = true; };
struct Z { static constexpr bool v = false; };
template <class X> concept V = X::v;
template <class X> concept Nope = X::nope;

template <class O> struct Or {
  template <class T> requires(O::nope || T::v) struct G { G(T, O) {} };
  template <class T> using A = G<T>;
};
template <class O> struct OrRight {
  template <class T> requires(T::v || O::nope) struct G { T t; O o; };
  template <class T> using A = G<T>;
};
template <class O> struct And {
  template <class T> requires(O::nope && T::v) struct G { G(T, O) {} };
  template <class T> using A = G<T>;
};
template <class O> struct AndRight {
  template <class T> requires(T::v && O::nope) struct G { T t; O o; };
  template <class T> using A = G<T>;
};
template <class O> struct Ctor {
  template <class T> struct G { G(T, O) requires(O::nope || T::v) {} };
  template <class T> using A = G<T>;
};
template <class O> struct CtorTemplate {
  template <class T> struct G {
    template <class U> requires(T::v || O::nope) G(T, U) {}
  };
  template <class T> using A = G<T>;
};
template <class O> struct Not {
  template <class T> requires(!O::nope || T::v) struct G { G(T, O) {} };
  template <class T> using A = G<T>;
};
template <class O> struct InConcept {
  template <class T> requires(Nope<O> || V<T>) struct G { G(T, O) {} };
  template <class T> using A = G<T>;
};
template <class O> struct Nested {
  template <class T> requires(requires { requires O::nope || T::v; })
  struct G { G(T, O) {} };
  template <class T> using A = G<T>;
};
template <class O> struct Fold {
  template <class T, class... U> requires(T::v || (O::nope || ... || U::v))
  struct G { G(T, O, U...) {} };
  template <class T, class... U> using A = G<T, U...>;
};
template <class Q> struct Outer {
  template <class O> struct M {
    template <class T> requires(Q::nope || T::v) struct G { G(T, O) {} };
    template <class T> using A = G<T>;
  };
};
template <class O> using Two = typename Outer<Z>::template M<O>;

#define FORM(M)                                                               \
  template <class T, class O>                                                 \
  constexpr auto p##M(int) -> decltype(typename M<O>::A{T{}, O{}}, 1) {       \
    return 1;                                                                 \
  }                                                                           \
  template <class T, class O> constexpr int p##M(long) { return 0; }          \
  constexpr int v##M() {                                                      \
    return pM(p##M, Y, Y) * 1000 + pM(p##M, Y, Z) * 100 +                     \
           pM(p##M, Z, Y) * 10 + pM(p##M, Z, Z);                              \
  }
#define pM(f, T, O) f<T, O>(0)
FORM(Or)
FORM(OrRight)
FORM(And)
FORM(AndRight)
FORM(Ctor)
FORM(CtorTemplate)
FORM(Not)
FORM(InConcept)
FORM(Nested)
FORM(Fold)
FORM(Two)

static_assert(vOr() == 1100 && vCtorTemplate() == 1100 && vTwo() == 1100);
int main() {
  if (vOr() != 1100) return 1;
  if (vOrRight() != 1100) return 2;
  if (vAnd() != 0) return 3;
  if (vAndRight() != 0) return 4;
  if (vCtor() != 1100) return 5;
  if (vCtorTemplate() != 1100) return 6;
  if (vNot() != 1100) return 7;
  if (vInConcept() != 1100) return 8;
  if (vNested() != 1100) return 10;
  if (vFold() != 1100) return 11;
  if (vTwo() != 1100) return 12;
}
