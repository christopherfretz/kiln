// [over.match.class.deduct]/1, [temp.constr.decl]/3: the implicit guides of
// a member class template that still check its constraint with the deduced
// argument in the enclosing one's place, where
// p1-member-template-guide-class-constraint-run.cpp has it right. Every
// `== 2` with `Z` below is to be `== 1`, as in clang 19, clang 22 and GCC:
// a constructor or constructor template with a constraint of its own, or a
// lambda-expression in the class template's constraint (WP-6258), and a
// deduction through an alias template (WP-6259). The constraint of `D` has
// no lambda-expression, but is more than 256 operators deep, where kiln
// stops looking for one (WP-6258).
//@ std: c++20
//@ expect: compile-ok
//@ skip(clang): pins kiln's answers that are to change (WP-6258, WP-6259)
#define ZEROS10(e) e + e + e + e + e + e + e + e + e + e
#define ZEROS100(e) ZEROS10(e) + ZEROS10(e) + ZEROS10(e) + ZEROS10(e) + ZEROS10(e) + \
                    ZEROS10(e) + ZEROS10(e) + ZEROS10(e) + ZEROS10(e) + ZEROS10(e)
struct Y { char c[1]; };
struct Z { char c[2]; };
template <class O> struct M {
  template <class T> requires(sizeof(O) == 1) struct C { C(T) requires(sizeof(T) > 0); };
  template <class T> requires(sizeof(O) == 1) struct U { template <class V> requires(sizeof(V) > 0) U(T, V); };
  // One constrained constructor is enough, also when another is called.
  template <class T> requires(sizeof(O) == 1) struct S { S(T); S(T, int) requires(sizeof(T) > 0); };
  template <class T> requires(sizeof(O) == 1 && [] { return true; }()) struct L { L(T); };
  template <class T>
    requires(sizeof(O) == 1 && ZEROS100(sizeof(O) * 0) + ZEROS100(sizeof(O) * 0) +
                                       ZEROS100(sizeof(O) * 0) == 0)
  struct D { D(T); };
  template <class T> requires(sizeof(O) == 1) struct G { G(T); };
  template <class T> using A = G<T>;
};
template <class T> using AY = M<Y>::G<T>;
template <class T> using AZ = M<Z>::G<T>;
#define PICK(name, ...)                                                                        \
  template <class T> constexpr auto name(int) -> decltype(__VA_ARGS__, 1) { return 1; }        \
  template <class T> constexpr int name(...) { return 2; }
PICK(c, M<Y>::C(T{}))
PICK(u, M<Y>::U(T{}, 1))
PICK(s, M<Y>::S(T{}))
PICK(l, M<Y>::L(T{}))
PICK(d, M<Y>::D(T{}))
PICK(m, M<Y>::A(T{}))
PICK(n, AY(T{}))
PICK(cz, M<Z>::C(T{}))
PICK(uz, M<Z>::U(T{}, 1))
PICK(sz, M<Z>::S(T{}))
PICK(lz, M<Z>::L(T{}))
PICK(mz, M<Z>::A(T{}))
PICK(nz, AZ(T{}))
static_assert(c<Z>(0) == 2 && u<Z>(0) == 2 && s<Z>(0) == 2 && l<Z>(0) == 2);
static_assert(d<Z>(0) == 2);
static_assert(m<Z>(0) == 2 && n<Z>(0) == 2);
// The enclosing argument decides against each of them.
static_assert(cz<Y>(0) == 2 && uz<Y>(0) == 2 && sz<Y>(0) == 2 && lz<Y>(0) == 2);
static_assert(mz<Y>(0) == 2 && nz<Y>(0) == 2);
