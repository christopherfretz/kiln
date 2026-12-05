// WP-4608. The nested template-id's argument type governs the qualifier
// match even when its own corresponding parameter uses a placeholder.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ skip(gcc): GCC 16.1 accepts the conversion in nested reference matching

template<auto &> struct Ref;
template<auto *> struct Ptr;
struct C { int m; const int cm; };
template<auto C::*> struct Member;
template<class T, auto T::*> struct DependentMember;
template<auto &...> struct Pack;

template<class> struct Match { static constexpr bool value = false; };
template<const auto &n> struct Match<Ref<n>> { static constexpr bool value = true; };
template<const auto *n> struct Match<Ptr<n>> { static constexpr bool value = true; };
template<const auto C::*n> struct Match<Member<n>> { static constexpr bool value = true; };
template<class T, const auto T::*n> struct Match<DependentMember<T, n>> {
  static constexpr bool value = true;
};
template<const auto &...ns> struct Match<Pack<ns...>> { static constexpr bool value = true; };

template<class> constexpr bool match = false;
template<const auto &n> constexpr bool match<Ref<n>> = true;
template<const auto *n> constexpr bool match<Ptr<n>> = true;
template<const auto C::*n> constexpr bool match<Member<n>> = true;
template<class T, const auto T::*n> constexpr bool match<DependentMember<T, n>> = true;
template<const auto &...ns> constexpr bool match<Pack<ns...>> = true;

template<const auto &n> char f(Ref<n> *);
template<const auto *n> char f(Ptr<n> *);
template<const auto C::*n> char f(Member<n> *);
template<class T, const auto T::*n> char f(DependentMember<T, n> *);
template<const auto &...ns> char f(Pack<ns...> *);
long f(...);

int v;
const int cv = 0, cw = 0;
static_assert(!Match<Ref<v>>::value && Match<Ref<cv>>::value);
static_assert(!Match<Ptr<&v>>::value && Match<Ptr<&cv>>::value);
static_assert(!Match<Member<&C::m>>::value && Match<Member<&C::cm>>::value);
static_assert(!Match<Pack<cv, v>>::value && Match<Pack<cv, cw>>::value && Match<Pack<>>::value);
static_assert(!match<Ref<v>> && match<Ref<cv>>);
static_assert(!match<Ptr<&v>> && match<Ptr<&cv>>);
static_assert(!match<Member<&C::m>> && match<Member<&C::cm>>);
static_assert(!match<Pack<cv, v>> && match<Pack<cv, cw>> && match<Pack<>>);
static_assert(__is_same(decltype(f((Ref<v> *)nullptr)), long));
static_assert(__is_same(decltype(f((Ref<cv> *)nullptr)), char));
static_assert(__is_same(decltype(f((Ptr<&v> *)nullptr)), long));
static_assert(__is_same(decltype(f((Ptr<&cv> *)nullptr)), char));
static_assert(__is_same(decltype(f((Member<&C::m> *)nullptr)), long));
static_assert(__is_same(decltype(f((Member<&C::cm> *)nullptr)), char));
static_assert(__is_same(decltype(f((Pack<cv, v> *)nullptr)), long));
static_assert(__is_same(decltype(f((Pack<cv, cw> *)nullptr)), char));
static_assert(__is_same(decltype(f((Pack<> *)nullptr)), char));

// Check the deferred placeholder type after substituting T.
static_assert(!Match<DependentMember<C, &C::m>>::value);
static_assert(Match<DependentMember<C, &C::cm>>::value);
static_assert(!match<DependentMember<C, &C::m>> && match<DependentMember<C, &C::cm>>);
static_assert(__is_same(decltype(f((DependentMember<C, &C::m> *)nullptr)), long));
static_assert(__is_same(decltype(f((DependentMember<C, &C::cm> *)nullptr)), char));

// At the primary's own placeholder slot, qualification conversion still works.
template<class T, auto &> struct DirectRef;
template<const auto &n> struct DirectRef<int, n> {};
template<class T, auto> struct DirectPtr;
template<const auto *n> struct DirectPtr<int, n> {};
DirectRef<int, v> ref;
DirectPtr<int, &v> ptr;
