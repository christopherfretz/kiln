//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-var-init-owner-typedef-cast.refs
// WP-5061 rule R3: a static data member initialized by an explicit cast to
// its class's own member typedef (`npos = static_cast<size_type>(-1)`) is
// proved when that typedef's substitution is recorded. Each `Use*` base
// clause reads one `npos`; its BaseClause key is complete (`unaccounted=0`)
// only where the rule proves the read, and every value-flip twin and hunt
// case below still charges (`unaccounted=1`). A member typedef of another
// class specialization is not taken on trust: its own substitution must pass
// the same rule.

template <bool B, class A, class C> struct Cond { typedef A type; };
template <class A, class C> struct Cond<false, A, C> { typedef C type; };
template <class T, unsigned long N> struct Probe { static const bool value = true; };
struct Thrower { Thrower() noexcept(false); };
struct NoThrow { NoThrow() noexcept; };

// Proved: a library-shaped chain of own typedefs, namespace-qualified
// template-ids, a member class template reached through `template`, and a
// default template argument.
template <class T> struct Alloc { typedef T value_type; };
namespace lib {
template <class A> struct ATraits {
  typedef unsigned long size_type;
  template <class U> struct rebind { typedef Alloc<U> other; };
};
} // namespace lib
template <class C, class A = Alloc<C>> struct Str {
  typedef typename lib::ATraits<A>::template rebind<C>::other CharAlloc;
  typedef lib::ATraits<CharAlloc> Traits;
  typedef typename Traits::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseStr : Probe<T, Str<T>::npos> {};
UseStr<char> str1;
UseStr<wchar_t> str2;

// Proved: an alias template whose Alias key is complete.
template <class T> using id_t = typename Cond<true, T, T>::type;
template <class T> struct ByAlias {
  typedef id_t<T> size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByAlias : Probe<T, ByAlias<T>::npos> {};
UseByAlias<unsigned long> by_alias1;
UseByAlias<unsigned char> by_alias2;

// Proved: `typename T::size_type` where the argument's own class declares it.
struct A8 { typedef unsigned char size_type; };
struct A64 { typedef unsigned long size_type; };
template <class T> struct ByArg {
  typedef typename T::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByArg : Probe<T, ByArg<T>::npos> {};
UseByArg<A8> by_arg1;
UseByArg<A64> by_arg2;

// Proved, hunt: a partial specialization selected by a structural match
// (complete PartialMatch key); the value flips with the selection.
template <class T> struct Tr { typedef unsigned long size_type; };
template <class T> struct Tr<T *> { typedef unsigned char size_type; };
template <class T> struct ByPartial {
  typedef typename Tr<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByPartial : Probe<T, ByPartial<T>::npos> {};
UseByPartial<char> by_partial1;
UseByPartial<char *> by_partial2;

// Twin, charges: the alias's substitution misses (`noexcept`), value flips.
template <class T> using nx_t = typename Cond<noexcept(T()), unsigned char, unsigned long>::type;
template <class T> struct ByMissAlias {
  typedef nx_t<T> size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByMissAlias : Probe<T, ByMissAlias<T>::npos> {};
UseByMissAlias<Thrower> by_miss_alias1;
UseByMissAlias<NoThrow> by_miss_alias2;

// Twin, charges: an alias in the qualifier has no concrete counterpart.
template <class T> using tr_t = Cond<true, T, T>;
template <class T> struct ByQualAlias {
  typedef typename tr_t<T>::type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByQualAlias : Probe<T, ByQualAlias<T>::npos> {};
UseByQualAlias<unsigned long> by_qual_alias1;
UseByQualAlias<unsigned char> by_qual_alias2;

// Proved: a member alias template named through `template` whose Alias key
// (`Outer<T>::m_t<T>`) is complete.
template <class A> struct Outer { template <class U> using m_t = typename Cond<true, U, U>::type; };
template <class T> struct ByMemberAlias {
  typedef typename Outer<T>::template m_t<T> size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByMemberAlias : Probe<T, ByMemberAlias<T>::npos> {};
UseByMemberAlias<unsigned long> by_member_alias1;
UseByMemberAlias<unsigned char> by_member_alias2;
// Twin, charges: the member alias's substitution misses (`noexcept`).
template <class A> struct OuterN {
  template <class U> using m_t = typename Cond<noexcept(U()), unsigned char, unsigned long>::type;
};
template <class T> struct ByMemberMiss {
  typedef typename OuterN<T>::template m_t<T> size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByMemberMiss : Probe<T, ByMemberMiss<T>::npos> {};
UseByMemberMiss<Thrower> by_member_miss1;
UseByMemberMiss<NoThrow> by_member_miss2;

// Hunt, charges: the partial match misses (`noexcept` in the match), whether
// the partial is accepted (NoThrow) or rejected (Thrower, primary used).
template <class T, class = void> struct TrM { typedef unsigned long size_type; };
template <class T> struct TrM<T, typename Cond<noexcept(T()), void, int>::type> {
  typedef unsigned char size_type;
};
template <class T> struct ByMissPartial {
  typedef typename TrM<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByMissPartial : Probe<T, ByMissPartial<T>::npos> {};
UseByMissPartial<Thrower> by_miss_partial1;
UseByMissPartial<NoThrow> by_miss_partial2;

// Hunt, charges: the member is found in a base of the named class.
template <class T> struct BaseT { typedef unsigned char size_type; };
template <class T> struct DerT : BaseT<T> {};
template <class T> struct ByBase {
  typedef typename DerT<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByBase : Probe<T, ByBase<T>::npos> {};
UseByBase<char> by_base;
// ... and through a template argument whose class inherits it.
struct DerA8 : A8 {};
UseByArg<DerT<char>> by_arg_base1;
UseByArg<DerA8> by_arg_base2;

// Hunt, charges: a value-dependent template argument in the typedef.
template <class T> struct BySizeof {
  typedef typename Cond<sizeof(T) == 1, unsigned char, unsigned long>::type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseBySizeof : Probe<T, BySizeof<T>::npos> {};
UseBySizeof<char> by_sizeof1;
UseBySizeof<int> by_sizeof2;

// Twin, charges: the cast target is a dependent type, not an own typedef of
// arithmetic type (an enumeration here).
enum Small : unsigned char {};
template <class T> struct ByEnum {
  typedef T dep_type;
  static const dep_type npos = static_cast<dep_type>(-1);
};
template <class T> struct UseByEnum : Probe<T, (unsigned long)ByEnum<T>::npos> {};
UseByEnum<Small> by_enum;

// Hunt, charges: a member typedef of another class specialization whose own
// substitution misses (`nx_t<T>`, `noexcept`); the value flips with it.
template <class T> struct Prov { typedef nx_t<T> size_type; };
template <class T> struct ByForeign {
  typedef typename Prov<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByForeign : Probe<T, ByForeign<T>::npos> {};
UseByForeign<Thrower> by_foreign1;
UseByForeign<NoThrow> by_foreign2;

// Twin, proved: the other class's member typedef substitutes through an
// alias with a complete Alias key.
template <class T> struct ProvOk { typedef id_t<T> size_type; };
template <class T> struct ByForeignOk {
  typedef typename ProvOk<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByForeignOk : Probe<T, ByForeignOk<T>::npos> {};
UseByForeignOk<unsigned long> by_foreign_ok1;
UseByForeignOk<unsigned char> by_foreign_ok2;

// Proved: the library shape through other classes' members. The traits
// class reads a partial specialization's typedef, and its member class reads
// the enclosing class's typedef and a member alias template through
// `template`.
template <class A> struct BTraits;
template <class T> struct BTraits<Alloc<T>> {
  typedef unsigned long size_type;
  template <class U> using rebind_alloc = Alloc<U>;
};
template <class A> struct XTraits {
  typedef BTraits<A> Base;
  typedef typename Base::size_type size_type;
  template <class U> struct rebind { typedef typename Base::template rebind_alloc<U> other; };
};
template <class C> struct StrB {
  typedef typename XTraits<Alloc<C>>::template rebind<C>::other CharAlloc;
  typedef XTraits<CharAlloc> Traits;
  typedef typename Traits::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseStrB : Probe<T, StrB<T>::npos> {};
UseStrB<char> str_b1;
UseStrB<wchar_t> str_b2;

// Hunt, charges: a member class reads its enclosing class's typedef whose
// substitution misses (`noexcept`).
template <class A> struct XN {
  typedef nx_t<A> sz;
  template <class U> struct rebind { typedef sz other; };
};
template <class T> struct ByNested {
  typedef typename XN<T>::template rebind<T>::other size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByNested : Probe<T, ByNested<T>::npos> {};
UseByNested<Thrower> by_nested1;
UseByNested<NoThrow> by_nested2;

// Defaults (round 2). A template-id's parameters past its written arguments
// took their defaults; each default's substitution must be recorded too.
// Twin, charges: a defaulted argument of a class template-id in a qualifier
// whose substitution misses (`noexcept`); the value flips with it.
template <class T, class U = typename Cond<noexcept(T()), unsigned char, unsigned long>::type>
struct TrD { typedef U size_type; };
template <class T> struct ByDefault {
  typedef typename TrD<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByDefault : Probe<T, ByDefault<T>::npos> {};
UseByDefault<Thrower> d1;
UseByDefault<NoThrow> d2;

// Twin, charges: the same class template-id in an own typedef.
template <class T> struct ByDefTraits {
  typedef TrD<T> Traits;
  typedef typename Traits::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByDefTraits : Probe<T, ByDefTraits<T>::npos> {};
UseByDefTraits<Thrower> dt1;
UseByDefTraits<NoThrow> dt2;

// Twin, charges: a non-type default (no DefaultArg key) selects a partial
// specialization; its written form is value-dependent.
template <class T, bool B = noexcept(T())> struct Wrap { typedef unsigned long type; };
template <class T> struct Wrap<T, true> { typedef unsigned char type; };
template <class T> struct ByWrap {
  typedef typename Wrap<T>::type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByWrap : Probe<T, ByWrap<T>::npos> {};
UseByWrap<Thrower> w1;
UseByWrap<NoThrow> w2;

// Twin, charges: an alias template's default, keyed by its converted
// arguments.
template <class T, class U = typename Cond<noexcept(T()), unsigned char, unsigned long>::type>
using dflt_t = U;
template <class T> struct ByDfltAlias {
  typedef dflt_t<T> size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByDfltAlias : Probe<T, ByDfltAlias<T>::npos> {};
UseByDfltAlias<Thrower> da1;
UseByDfltAlias<NoThrow> da2;

// Proved: a non-dependent default, used as written; a default naming an
// earlier parameter through a class template-id (complete DefaultArg key).
template <class T, class U = unsigned long> struct TrN { typedef U size_type; };
template <class T> struct ByNonDep {
  typedef typename TrN<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByNonDep : Probe<T, ByNonDep<T>::npos> {};
UseByNonDep<char> nd1;
template <class T, class A = Alloc<T>> struct TrA { typedef typename A::value_type size_type; };
template <class T> struct ByEarlier {
  typedef typename TrA<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByEarlier : Probe<T, ByEarlier<T>::npos> {};
UseByEarlier<unsigned char> e1;
UseByEarlier<unsigned long> e2;
// Hunt, charges: an earlier-parameter default that misses.
template <class T, class A = typename Cond<noexcept(T()), Alloc<unsigned char>, Alloc<unsigned long>>::type>
struct TrAN { typedef typename A::value_type size_type; };
template <class T> struct ByEarlierMiss {
  typedef typename TrAN<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByEarlierMiss : Probe<T, ByEarlierMiss<T>::npos> {};
UseByEarlierMiss<Thrower> em1;
UseByEarlierMiss<NoThrow> em2;

// Hunt, charges: the primary's default used by a partial specialization.
template <class T, class U = typename Cond<noexcept(T()), unsigned char, unsigned long>::type, class = void>
struct PD { typedef unsigned short size_type; };
template <class T, class U> struct PD<T, U, void> { typedef U size_type; };
template <class T> struct ByPartialDefault {
  typedef typename PD<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByPartialDefault : Probe<T, ByPartialDefault<T>::npos> {};
UseByPartialDefault<Thrower> pd1;
UseByPartialDefault<NoThrow> pd2;

// Hunt, charges: a nested default (the default's own template-id uses a
// default whose key misses).
template <class T, class U = typename TrD<T>::size_type> struct NestD { typedef U size_type; };
template <class T> struct ByNestedDefault {
  typedef typename NestD<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByNestedDefault : Probe<T, ByNestedDefault<T>::npos> {};
UseByNestedDefault<Thrower> nn1;
UseByNestedDefault<NoThrow> nn2;

// Hunt, charges: a default in a member alias template.
template <class A> struct OuterD {
  template <class U, class V = typename Cond<noexcept(U()), unsigned char, unsigned long>::type>
  using m_t = V;
};
template <class T> struct ByMemberDefault {
  typedef typename OuterD<T>::template m_t<T> size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByMemberDefault : Probe<T, ByMemberDefault<T>::npos> {};
UseByMemberDefault<Thrower> md1;
UseByMemberDefault<NoThrow> md2;

// Hunt, charges: a default reached through another class's member typedef.
template <class T> struct ProvD { typedef typename TrD<T>::size_type size_type; };
template <class T> struct ByForeignDefault {
  typedef typename ProvD<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByForeignDefault : Probe<T, ByForeignDefault<T>::npos> {};
UseByForeignDefault<Thrower> fd1;
UseByForeignDefault<NoThrow> fd2;

// Proved: defaults with no DefaultArg key whose written form passes the
// same grammar (a template parameter), for a class and an alias template.
template <class T, class U = T> struct TrT { typedef U size_type; };
template <class T> struct ByTrivialDefault {
  typedef typename TrT<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByTrivialDefault : Probe<T, ByTrivialDefault<T>::npos> {};
UseByTrivialDefault<unsigned char> t1;
UseByTrivialDefault<unsigned long> t2;
template <class T, class U = T> using same_t = U;
template <class T> struct BySameAlias {
  typedef same_t<T> size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseBySameAlias : Probe<T, BySameAlias<T>::npos> {};
UseBySameAlias<unsigned char> s1;
UseBySameAlias<unsigned long> s2;
