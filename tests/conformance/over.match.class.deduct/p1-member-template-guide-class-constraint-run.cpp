// [over.match.class.deduct]/1, [temp.constr.decl]/3: the implicit guides of
// a member class template of a class template specialization keep the class
// template's constraints, checked with the enclosing specialization's
// arguments at their own level: `O` is the enclosing argument and `T` the
// deduced one. Each case picks between the constrained guide and a
// fallback, with both answers of the constraint, and arguments that differ
// so that a level read in another's place gives another value.
//@ std: c++20
//@ expect: run
struct Y {
  static constexpr bool v = true;
  static constexpr int n = 1;
  char c[1];
};
struct Z {
  static constexpr bool v = false;
  static constexpr int n = 2;
  char c[2];
};
struct Fallback {
  static constexpr int n = 9;
};
template <class X> concept V = X::v;
template <class A, class B> concept Lt = (A::n < B::n);
template <class T, class O> concept Gt = Lt<O, T>;

// Whether `F::G(args...)` deduces: 1 or 2. The class is concrete in each
// use, the arguments are not.
#define PICK(name, ...)                                                        \
  template <class A, class B> auto name(A a, B b, int) -> decltype(__VA_ARGS__, 1) { return 1; } \
  template <class A, class B> int name(A, B, long) { return 2; }

// Constructor: a constraint on both levels, on each alone, as a concept.
template <class O> struct Ctor {
  template <class T> requires(O::n < T::n) struct Both { Both(T, O) {} };
  template <class T> requires(O::v) struct Outer { Outer(T, O) {} };
  template <class T> requires(T::v) struct Inner { Inner(T, O) {} };
  template <Gt<O> T> struct Type { Type(T, O) {} };
  template <class T> requires V<O> && (!V<T>) struct Con { Con(T, O) {} };
};
PICK(both_y, Ctor<Y>::Both(a, b))
PICK(both_z, Ctor<Z>::Both(a, b))
PICK(outer_y, Ctor<Y>::Outer(a, b))
PICK(outer_z, Ctor<Z>::Outer(a, b))
PICK(inner_y, Ctor<Y>::Inner(a, b))
PICK(inner_z, Ctor<Z>::Inner(a, b))
PICK(type_y, Ctor<Y>::Type(a, b))
PICK(type_z, Ctor<Z>::Type(a, b))
PICK(con_y, Ctor<Y>::Con(a, b))
PICK(con_z, Ctor<Z>::Con(a, b))

// Constructor template.
template <class O> struct CtorT {
  template <class T> requires(O::n < T::n) struct G {
    template <class U> G(T, U) {}
  };
};
PICK(ct_y, CtorT<Y>::G(a, b))
PICK(ct_z, CtorT<Z>::G(a, b))

// Aggregate deduction candidate.
template <class O> struct Agg {
  template <class T> requires(O::n < T::n) struct G {
    T t;
    O o;
  };
};
PICK(agg_y, Agg<Y>::G{a, b})
PICK(agg_z, Agg<Z>::G{a, b})

// Two enclosing levels, the constraint naming all three.
template <class P> struct Two {
  template <class O> struct N {
    template <class T> requires(P::n == 1 && O::n < T::n) struct G { G(T, O) {} };
  };
};
PICK(two_yy, Two<Y>::N<Y>::G(a, b))
PICK(two_yz, Two<Y>::N<Z>::G(a, b))
PICK(two_zy, Two<Z>::N<Y>::G(a, b))

// Three enclosing levels, a class that is no template between them.
template <class P> struct Three {
  template <class Q> struct A {
    struct B {
      template <class O> struct N {
        template <class T> requires(P::n < Q::n && O::n < T::n) struct G { G(T, O) {} };
      };
    };
  };
};
PICK(three_y, Three<Y>::A<Z>::B::N<Y>::G(a, b))
PICK(three_z, Three<Y>::A<Z>::B::N<Z>::G(a, b))
PICK(three_zy, Three<Z>::A<Y>::B::N<Y>::G(a, b))

// An atom the enclosing argument makes invalid is unsatisfied, not an
// error, and the other side of the disjunction decides.
template <class O> struct Lazy {
  template <class T> requires(O::nope || T::v) struct G { G(T, O) {} };
};
PICK(lazy_y, Lazy<Z>::G(a, b))

// The copy deduction candidate: `G<Z>` again, though `Fallback` takes
// anything.
template <class O> struct Copy {
  template <class T> requires(O::n < T::n) struct G {
    static constexpr int k = T::n;
    G(T, O) {}
    G(const G &) = default;
  };
  G(...) -> G<Fallback>;
};

// No constructor: the guide without parameters. The unsatisfied side is in
// p1-member-template-guide-class-constraint-unsatisfied.cpp.
template <class O> struct Def {
  template <class T = Z> requires(O::n < T::n) struct G {
    static constexpr int k = T::n;
  };
  template <Gt<O> T = Z> struct H {
    static constexpr int k = T::n;
  };
};

// A pack head.
template <class... O> struct Pack {
  template <class... T> requires((sizeof(O) + ...) < (sizeof(T) + ...)) struct G { G(T...) {} };
};
PICK(pack_y, Pack<Y, Y>::G(a, b))
PICK(pack_z, Pack<Z, Z>::G(a, b))

// A partial specialization around it, and a constraint that names a member.
template <class O> struct Part;
template <class O> struct Part<O *> {
  template <class T> static constexpr bool less = O::n < T::n;
  template <class T> requires(less<T>) struct G { G(T, O) {} };
};
PICK(part_y, Part<Y *>::G(a, b))
PICK(part_z, Part<Z *>::G(a, b))

int main() {
  Y y;
  Z z;
  if (both_y(z, y, 0) != 1 || both_y(y, y, 0) != 2 || both_z(y, z, 0) != 2 || both_z(z, z, 0) != 2) return 1;
  if (outer_y(z, y, 0) != 1 || outer_z(y, z, 0) != 2) return 2;
  if (inner_y(z, y, 0) != 2 || inner_z(y, z, 0) != 1) return 3;
  if (type_y(z, y, 0) != 1 || type_z(y, z, 0) != 2) return 4;
  if (con_y(z, y, 0) != 1 || con_y(y, y, 0) != 2 || con_z(y, z, 0) != 2) return 5;
  if (ct_y(z, 1, 0) != 1 || ct_y(y, 1, 0) != 2 || ct_z(y, 1, 0) != 2) return 6;
  if (agg_y(z, y, 0) != 1 || agg_z(y, z, 0) != 2) return 7;
  if (two_yy(z, y, 0) != 1 || two_yz(y, z, 0) != 2 || two_zy(z, y, 0) != 2) return 9;
  if (three_y(z, y, 0) != 1 || three_z(y, z, 0) != 2 || three_zy(z, y, 0) != 2) return 11;
  if (lazy_y(y, z, 0) != 1 || lazy_y(z, z, 0) != 2) return 12;
  Copy<Y>::G<Z> g(z, y);
  Copy<Y>::G c(g);
  if (c.k != 2) return 13;
  Def<Y>::G dy;
  Def<Y>::H hy{};
  if (dy.k != 2 || hy.k != 2) return 14;
  if (pack_y(z, z, 0) != 1 || pack_z(y, y, 0) != 2) return 10;
  if (part_y(z, y, 0) != 1 || part_y(y, y, 0) != 2 || part_z(y, z, 0) != 2) return 15;
  return 0;
}
