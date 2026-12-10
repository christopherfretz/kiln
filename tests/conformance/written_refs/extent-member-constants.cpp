// A static data member or enumerator of a class template specialization
// whose written initializer is a pure dependent value form is no unkeyed
// read (WP-5072, spec/ast.md §18.14.11): an enumerator gets the same proof
// as a static data member, and a cast whose written type names a typedef
// member of the class (the current instantiation) with a builtin concrete
// type is pure, since that typedef is a member declaration instantiated
// with its class, whose entity extent and keys hold its evaluations.
// `std::basic_string<char>` reads both while it is completed
// (`npos = static_cast<size_type>(-1)`, `_S_local_capacity = 15 /
// sizeof(_CharT)` in an anonymous union's array bound); `Str` is its shape,
// so a trait reading `Str<char>` stays complete (A). Each read still
// charges where it reads an unkeyed part, for a `true` answer and for a
// `false` one (B, value flips through `W<T>`'s noexcept): a cast to a
// dependent name, a member typedef whose own declaration (or the
// allocator-traits or char-traits class it names) reads the noexcept, an
// impure enumerator in an array bound, an implicit enumerator after one, an
// enumerator over a template record's layout. A typedef whose evaluation an
// alias key holds charges that key, and the trait reading the class is
// complete exactly as when the typedef is read directly (C).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: extent-member-constants.refs

template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta { int d; };
struct Other {};
template <class F, class T> using Conv = IC<bool, __is_convertible(F, T)>;
// `unsigned char` for `int` (W<int>() is noexcept), `unsigned long` else.
#define NOEXW(T) typename Pick<noexcept(W<T>()), unsigned char, unsigned long>::type

// A. Complete: the shape of `basic_string<char>`.
template <class C> struct Al { using size_type = unsigned long; using value_type = C; };
template <class A> struct ATr { using size_type = typename A::size_type; };
template <class C> struct ChTr { using char_type = C; using int_type = int; };
template <class C, class Tr = ChTr<C>, class A = Al<C>> struct Str {
  typedef typename ATr<A>::size_type size_type;
  typedef typename Tr::int_type int_type;
  static const size_type npos = static_cast<size_type>(-1);
  enum { cap = 15 / sizeof(C) };
  union { C buf[cap + 1]; size_type acap; };
  size_type len;
};
using a1 = Conv<Str<char>, Meta>;
// Both read in the conversion function's type.
template <class C, class A = Al<C>> struct StrR {
  typedef typename ATr<A>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
  enum { cap = 15 / sizeof(C) };
  operator typename Pick<(npos > 255 && cap > 3), Meta, Other>::type() const;
};
using a2 = Conv<StrR<char>, Meta>;

// B1. A cast to a dependent name.
template <class C> struct B1 {
  static const unsigned long npos = static_cast<NOEXW(C)>(-1);
  operator typename Pick<(npos > 255), Meta, Other>::type() const;
};
using b1i = Conv<B1<int>, Meta>;
using b1l = Conv<B1<long>, Meta>;
// B2. A member typedef whose declaration reads the noexcept.
template <class C> struct B2 {
  typedef NOEXW(C) size_type;
  static const unsigned long npos = static_cast<size_type>(-1);
  operator typename Pick<(npos > 255), Meta, Other>::type() const;
};
using b2i = Conv<B2<int>, Meta>;
using b2l = Conv<B2<long>, Meta>;
// B3. The typedef names an allocator-traits class's member that reads it.
template <class C> struct AlN { using value_type = C; };
template <class A> struct ATrN { using size_type = NOEXW(typename A::value_type); };
template <class C, class A = AlN<C>> struct B3 {
  typedef typename ATrN<A>::size_type size_type;
  static const unsigned long npos = static_cast<size_type>(-1);
  operator typename Pick<(npos > 255), Meta, Other>::type() const;
};
using b3i = Conv<B3<int>, Meta>;
using b3l = Conv<B3<long>, Meta>;
// B4. The typedef names a char-traits class's member that reads it.
template <class C> struct TrN { using int_type = NOEXW(C); };
template <class C, class Tr = TrN<C>> struct B4 {
  typedef typename Tr::int_type int_type;
  static const unsigned long eof = static_cast<int_type>(-1);
  operator typename Pick<(eof > 255), Meta, Other>::type() const;
};
using b4i = Conv<B4<int>, Meta>;
using b4l = Conv<B4<long>, Meta>;
// B5. An impure enumerator read in an anonymous union's array bound.
template <class C> struct B5 {
  enum { cap = noexcept(W<C>()) ? 15 : 0 };
  union { C buf[cap + 1]; unsigned long acap; };
  operator typename Pick<(sizeof(buf) > 8), Meta, Other>::type() const;
};
using b5i = Conv<B5<int>, Meta>;
using b5l = Conv<B5<long>, Meta>;
// B6. An implicit enumerator value after an impure one.
template <class C> struct B6 {
  enum { c0 = noexcept(W<C>()) ? 14 : 0, c1 };
  operator typename Pick<(c1 > 8), Meta, Other>::type() const;
};
using b6i = Conv<B6<int>, Meta>;
using b6l = Conv<B6<long>, Meta>;
// B7. An enumerator over a template record's layout.
template <class C> struct Box { NOEXW(C) v[8]; };
template <class C> struct B7 {
  enum { cap = sizeof(Box<C>) / 8 };
  operator typename Pick<(cap > 4), Meta, Other>::type() const;
};
using b7i = Conv<B7<int>, Meta>;
using b7l = Conv<B7<long>, Meta>;

// C. The alias key `NoexW<T>` holds the noexcept (charged); the class
// reading its typedef, through `npos` (C1) or directly (C2), is complete.
template <class T> using NoexW = Pick<noexcept(W<T>()), unsigned char, unsigned long>;
template <class C> struct C1 {
  typedef typename NoexW<C>::type size_type;
  static const unsigned long npos = static_cast<size_type>(-1);
  operator typename Pick<(npos > 255), Meta, Other>::type() const;
};
using c1i = Conv<C1<int>, Meta>;
using c1l = Conv<C1<long>, Meta>;
template <class C> struct C2 {
  typedef typename NoexW<C>::type size_type;
  operator typename Pick<(sizeof(size_type) > 1), Meta, Other>::type() const;
};
using c2i = Conv<C2<int>, Meta>;
using c2l = Conv<C2<long>, Meta>;

static_assert(!a1::value && a2::value);
static_assert(!b1i::value && b1l::value && !b2i::value && b2l::value);
static_assert(!b3i::value && b3l::value && !b4i::value && b4l::value);
static_assert(b5i::value && !b5l::value && b6i::value && !b6l::value);
static_assert(!b7i::value && b7l::value);
static_assert(!c1i::value && c1l::value && !c2i::value && c2l::value);
