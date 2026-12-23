// [over.match.class.deduct]/1, [temp.constr.atomic]/3: a lambda-expression
// in the requires-clause of a constructor of a member class template names
// the enclosing argument and the deduced one, also when the deduction that
// first needs the guides is an unevaluated operand.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): clang 22 finds the lambda's call operator not viable ("substituted constraint expression is ill-formed")
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class O> struct M {
  template <class T> struct G {
    G(T, O) requires([]<class W>(W, O) { return sizeof(W) > sizeof(O); }(T{}, O{})) {}
  };
};
template <class O, class T> concept Deduces = requires(O o, T t) { M<Y>::G(t, o); };
static_assert(__is_same(decltype(M<Y>::G(Z{}, Y{})), M<Y>::G<Z>));
static_assert(Deduces<Y, Z> && !Deduces<Y, Y>);
M<Y>::G g{Z{}, Y{}};
