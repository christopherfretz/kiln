// While a template's definition holds an error of a trait's computation
// (nothrow-trait-put-back-run.cpp), an initializer or a noexcept-specifier
// may also need the definition of an implicit member: of a constructor, by
// a temporary, of a comparison, by its use. Such a definition is put back
// too, and the next use defines the member: its class has the same traits,
// its objects the same members, as for a type the trait never met
// (WP-5832).
//@ std: c++20
//@ expect: run
//@ stdout: 51615157 51615157
//@ skip(clang): clang diagnoses the error at the template's definition
extern "C" int printf(const char *, ...);
template <class U> struct Q { Q() noexcept(sizeof(U) == 4) {} };
template <class U> struct Equal {
  bool operator==(const Equal &) const noexcept(sizeof(U) == 4) { return true; }
};
struct Base { int b; Base(int x) : b(x) {} };

// The implicit constructor, defaulted ones, with their own specification,
// which is known before the definition is made, and one of a derived class.
template <class U> struct Implicit { int a = 5; int k = noexcept(Q<U>()); int c = 6; };
template <class U> struct Explicit { int k = noexcept(Q<U>()); Explicit() = default; };
template <class U> struct Specified { int k = noexcept(Q<U>()); Specified() noexcept = default; };
template <class U> struct Defaulted {
  int k = noexcept(Q<U>()); int c = 5;
  constexpr Defaulted() noexcept = default;
};
template <class U> struct Derived : Defaulted<U> { int d = 1; };
// An inheriting constructor.
template <class U> struct Inherits : Base { using Base::Base; int k = noexcept(Q<U>()); int c = 5; };
// An inheriting constructor again, needed after the held error: the member's
// own noexcept-specifier fails first, for the destructor of the temporary or
// the constructor that `S<U>(1)` runs, then the constructor is not defined at
// all, so that its first real use defines it (a link error otherwise).
struct Silent { int s; Silent(int x) noexcept : s(x) {} };
template <class U> struct Sibling : Silent { using Silent::Silent; Q<U> q; };
// A comparison.
template <class U> struct Compared {
  Equal<U> e;
  bool operator==(const Compared &) const = default;
};

template <class U> struct A { int k = Implicit<U>().k; };
template <class U> struct B { A<U> a; B() noexcept(Implicit<U>().k == 1) {} };
template <class U> struct C { int k = Defaulted<U>().k; };
template <class U> struct D { int k = Derived<U>().k; };
template <class U> struct E { int k = Inherits<U>(1).k; };
template <class U> struct F { int k = Compared<U>() == Compared<U>(); };
template <class U> struct G { Implicit<U> *p = new Implicit<U>(); };
template <class U> struct H { int k = Explicit<U>().k; };
template <class U> struct I { int k = Specified<U>().k; };
template <class U> struct J { int k = (Sibling<U>(1), 1); };

struct Later;
template <template <class> class X> struct Holds { X<Later> x; };
template <class T> int f() {
  return __is_nothrow_constructible(Holds<A>) + __is_nothrow_constructible(Holds<B>)
         + __is_nothrow_constructible(Holds<C>) + __is_nothrow_constructible(Holds<D>)
         + __is_nothrow_constructible(Holds<E>) + __is_nothrow_constructible(Holds<F>)
         + __is_nothrow_constructible(Holds<G>) + __is_nothrow_constructible(Holds<H>)
         + __is_nothrow_constructible(Holds<I>) + __is_nothrow_constructible(Holds<J>);
}
struct Later { int i; };
struct Other { int i; };

template <template <class> class X> constexpr bool same =
    __is_constructible(X<Later>) == __is_constructible(X<Other>)
    && __is_constructible(X<Later>, int) == __is_constructible(X<Other>, int)
    && __is_constructible(X<Later>, const X<Later> &) == __is_constructible(X<Other>, const X<Other> &)
    && __is_nothrow_constructible(X<Later>) == __is_nothrow_constructible(X<Other>)
    && __is_nothrow_constructible(X<Later>, int) == __is_nothrow_constructible(X<Other>, int);
template <template <class> class X> constexpr bool good =
    __is_constructible(X<Later>) && __is_constructible(X<Later>, const X<Later> &)
    && __is_nothrow_constructible(X<Later>) && noexcept(X<Later>());
static_assert(good<Implicit> && good<Explicit> && good<Specified> && good<Defaulted> && good<Derived>);
static_assert(good<Compared> && noexcept(Compared<Later>() == Compared<Later>()));
static_assert(__is_constructible(Inherits<Later>, int) && !__is_constructible(Inherits<Later>));
static_assert(!__is_nothrow_constructible(Inherits<Later>, int));
static_assert(good<A> && good<B> && good<C> && good<D> && good<F> && good<H> && good<I>);
static_assert(__is_constructible(E<Later>) && !__is_nothrow_constructible(E<Later>));
static_assert(__is_constructible(G<Later>) && !__is_nothrow_constructible(G<Later>));
static_assert(same<Implicit> && same<Explicit> && same<Specified> && same<Defaulted> && same<Derived>
              && same<Inherits> && same<Compared>);
static_assert(same<A> && same<B> && same<C> && same<D> && same<E> && same<F> && same<G>
              && same<H> && same<I>);

template <class U> void show(const char *end) {
  Implicit<U> i;
  Derived<U> d;
  Inherits<U> h(1);
  Sibling<U> s(7);
  bool all = A<U>().k && B<U>().a.k && C<U>().k && D<U>().k && E<U>().k && F<U>().k && G<U>().p->k
             && H<U>().k && I<U>().k;
  printf("%d%d%d%d%d%d%d%d%s", i.a, i.k, i.c, d.k, d.c, h.k & all, h.c, s.s, end);
}
int main() {
  show<Later>(" ");
  show<Other>("\n");
}
