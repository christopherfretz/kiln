// [temp.expl.spec]/2 (CWG727), [dcl.fct.spec]/3, [over.match.copy]/1.1,
// [over.match.funcs.general]/8 (WP-3861): a class-scope explicit
// specialization of a constructor template of a CLASS TEMPLATE declares
// the template's specialization, so it keeps the template's
// explicit-specifier (a plain `explicit`, or `explicit(expr)` evaluated
// with the specialization's arguments and the enclosing class's), in every
// instantiation of the class. Copy-initialization and implicit conversions
// do not consider an explicit one; overload resolution sees that too.
//@ expect: compile-ok
//@ std: c++20
//@ strict-diags

// 1. The reported cases: explicit(expr) on the template's own parameter,
// plain `explicit`, and explicit(expr) on both levels.
template <class T> struct W { template <class U> explicit(sizeof(U) > 1) W(U) {} template <> W(short) {} };
static_assert(!__is_convertible(short, W<int>));
template <class T> struct W2 { template <class U> explicit W2(U) {} template <> W2(short) {} };
static_assert(!__is_convertible(short, W2<int>));
template <class T> struct W3 { template <class U> explicit(sizeof(U) > sizeof(T)) W3(U) {} template <> W3(long) {} };
static_assert(!__is_convertible(long, W3<int>));
static_assert(__is_constructible(W<int>, short));
static_assert(__is_constructible(W2<int>, short));
static_assert(__is_constructible(W3<int>, long));

// 2. explicit(expr) that evaluates to false: a converting constructor.
template <class T> struct V {
  template <class U> explicit(sizeof(U) > sizeof(T)) V(U) {}
  template <> V(char) {}
  template <> V(long) {}
};
static_assert(__is_convertible(char, V<int>));
static_assert(!__is_convertible(long, V<int>));
static_assert(__is_convertible(long, V<long>));
V<int> v_copy = 'c';
V<int> v_direct(1L);
V<long> v_copy2 = 1L;

// 3. Overload resolution: the explicit specialization is not a converting
// constructor, so the ellipsis wins for the copy-initialized parameter.
char f(...);
int f(W<int>);
static_assert(sizeof(f((short)1)) == 1);
char g(...);
int g(V<int>);
static_assert(sizeof(g('c')) == sizeof(int));
static_assert(sizeof(g(1L)) == 1);

// 4. A specialization whose parameters name the enclosing parameter, and
// one no template deduces in the pattern (`Q(T)` of `Q(U *)`), matched in
// each instantiation of the class.
template <class T> struct P {
  template <class U> explicit P(U, T) {}
  template <class U> explicit P(U) {}
  template <> P(T) {}
  template <> P(int, T) {}
};
static_assert(__is_constructible(P<char>, int, char));
static_assert(!__is_convertible(char, P<char>));
static_assert(__is_constructible(P<char>, char));
template <class T> struct Q {
  template <class U> explicit(sizeof(U) > 1) Q(U *) {}
  template <> Q(T) {}
};
static_assert(!__is_convertible(int *, Q<int *>));
static_assert(__is_convertible(char *, Q<char *>));
static_assert(__is_constructible(Q<int *>, int *));

// 5. Controls: a non-template class, and the out-of-class member
// specialization of a class template specialization.
struct N { template <class U> explicit(sizeof(U) > 1) N(U) {} template <> N(short) {} };
static_assert(!__is_convertible(short, N));
template <class T> struct W4 { template <class U> explicit(sizeof(U) > 1) W4(U) {} };
template <> template <> W4<int>::W4(short) {}
static_assert(!__is_convertible(short, W4<int>));
