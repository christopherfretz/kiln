//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-var-init-owner-typedef-cast.refs
// WP-5061 rule R3: a static data member initialized by an explicit cast to
// its class's own member typedef (`npos = static_cast<size_type>(-1)`) is
// proved when that typedef's substitution is recorded. Each `Use*` base
// clause reads one `npos`; its BaseClause key is complete (`unaccounted=0`)
// only where the rule proves the read, and every value-flip twin and hunt
// case below still charges (`unaccounted=1`), except the P2 boundary.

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

// Hunt, charges: a member alias template named through `template`.
template <class A> struct Outer { template <class U> using m_t = typename Cond<true, U, U>::type; };
template <class T> struct ByMemberAlias {
  typedef typename Outer<T>::template m_t<T> size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByMemberAlias : Probe<T, ByMemberAlias<T>::npos> {};
UseByMemberAlias<unsigned long> by_member_alias1;
UseByMemberAlias<unsigned char> by_member_alias2;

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

// P2 boundary, proved: a member typedef of another class specialization is
// that class's declaration, held at the base bar (WP-4996 P2), even where
// its own substitution evaluated `noexcept`.
template <class T> struct Prov { typedef nx_t<T> size_type; };
template <class T> struct ByForeign {
  typedef typename Prov<T>::size_type size_type;
  static const size_type npos = static_cast<size_type>(-1);
};
template <class T> struct UseByForeign : Probe<T, ByForeign<T>::npos> {};
UseByForeign<Thrower> by_foreign1;
UseByForeign<NoThrow> by_foreign2;
