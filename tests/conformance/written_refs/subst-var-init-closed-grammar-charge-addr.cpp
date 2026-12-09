//@ expect: compile-ok
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-var-init-closed-grammar-charge-addr.refs
// WP-4996: VarInit fails closed for every address-probe argument placed off
// position (member typedef, nested class, nested enum, alias template, nested
// template argument, return type, class-level qualifier) and for every
// address-probe target that is not a fixed direct member function (dependent
// noexcept, auto return type, member function template, plain+template
// overload set, static data member, inherited base member) in both selected
// and failing candidates.

template <class T, T v>
struct IC {
  static constexpr T value = v;
};

template <class T>
T &&declval() noexcept;

void probe_fn(int) noexcept;
void probe_fn(long);

int pick_ret(int);
long pick_ret(long);

template <bool B, class T = void>
struct EI {};
template <class T>
struct EI<true, T> {
  using type = T;
};

template <bool B, class A, class C>
struct CondT {
  using type = A;
};
template <class A, class C>
struct CondT<false, A, C> {
  using type = C;
};

template <class T>
struct InnerCtor {
  template <class U = T>
  InnerCtor() noexcept(noexcept(probe_fn(declval<U>())));
};
template <class T>
struct WrapCtor {
  InnerCtor<T> m;
};

template <class S, S>
struct SameType {
  using type = int;
  struct Nested {};
  enum NestedEnum {};
};
template <class S, S>
struct SameDecl;
template <class S, S>
using SameAlias = int;
template <class>
struct Box;

// --- 1. Address argument off position ---

template <class T>
struct DepNoexceptProv {
  static void f() noexcept(noexcept(probe_fn(declval<T>())));
};

// 1a. Member typedef qualifier: typename SameType<Sig, &U::f>::type *
template <class T>
struct HasOffTypedef {
  using Sig = void (*)() noexcept;
  template <class U>
  static char test(typename SameType<Sig, &U::f>::type *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<DepNoexceptProv<T>>(0)) == 1;
};
template <class T>
struct UseOffTypedef : IC<bool, HasOffTypedef<T>::value> {};
static_assert(UseOffTypedef<int>::value);
static_assert(!UseOffTypedef<long>::value);

// 1b. Nested class qualifier: typename SameType<Sig, &U::f>::Nested *
template <class T>
struct HasOffNestedClass {
  using Sig = void (*)() noexcept;
  template <class U>
  static char test(typename SameType<Sig, &U::f>::Nested *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<DepNoexceptProv<T>>(0)) == 1;
};
template <class T>
struct UseOffNestedClass : IC<bool, HasOffNestedClass<T>::value> {};
static_assert(UseOffNestedClass<int>::value);
static_assert(!UseOffNestedClass<long>::value);

// 1c. Nested enum qualifier: typename SameType<Sig, &U::f>::NestedEnum *
template <class T>
struct HasOffNestedEnum {
  using Sig = void (*)() noexcept;
  template <class U>
  static char test(typename SameType<Sig, &U::f>::NestedEnum *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<DepNoexceptProv<T>>(0)) == 1;
};
template <class T>
struct UseOffNestedEnum : IC<bool, HasOffNestedEnum<T>::value> {};
static_assert(UseOffNestedEnum<int>::value);
static_assert(!UseOffNestedEnum<long>::value);

// 1d. Alias template dropping &U::f: SameAlias<Sig, &U::f> *
template <class T>
struct HasOffAlias {
  using Sig = void (*)() noexcept;
  template <class U>
  static char test(SameAlias<Sig, &U::f> *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<DepNoexceptProv<T>>(0)) == 1;
};
template <class T>
struct UseOffAlias : IC<bool, HasOffAlias<T>::value> {};
static_assert(UseOffAlias<int>::value);
static_assert(!UseOffAlias<long>::value);

// 1e. Nested template argument: Box<typename SameType<Sig, &U::f>::type> *
template <class T>
struct HasOffNestedArg {
  using Sig = void (*)() noexcept;
  template <class U>
  static char test(Box<typename SameType<Sig, &U::f>::type> *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<DepNoexceptProv<T>>(0)) == 1;
};
template <class T>
struct UseOffNestedArg : IC<bool, HasOffNestedArg<T>::value> {};
static_assert(UseOffNestedArg<int>::value);
static_assert(!UseOffNestedArg<long>::value);

// 1f. Address argument in return type: typename SameType<Sig, &U::f>::type *test(int)
template <class T>
struct HasOffReturn {
  using Sig = void (*)() noexcept;
  template <class U>
  static typename SameType<Sig, &U::f>::type *test(int);
  template <class U>
  static char test(...);
  static const bool value = sizeof(test<DepNoexceptProv<T>>(0)) == sizeof(int *);
};
template <class T>
struct UseOffReturn : IC<bool, HasOffReturn<T>::value> {};
static_assert(UseOffReturn<int>::value);
static_assert(!UseOffReturn<long>::value);

// 1g. Qualified by class-level Prov<T> instead of own parameter U
template <class T>
struct HasOffClassQual {
  using Sig = void (*)() noexcept;
  template <class U>
  static char test(SameDecl<Sig, &DepNoexceptProv<T>::f> *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<T>(0)) == 1;
};
template <class T>
struct UseOffClassQual : IC<bool, HasOffClassQual<T>::value> {};
static_assert(UseOffClassQual<int>::value);

// --- 2. Address target not fixed (selected and failing candidates) ---

// 2a. Dependent noexcept on target (selected for int, failing for long, plus flipped)
template <class T>
struct HasTargetDepNoexcept {
  using Sig = void (*)() noexcept;
  template <class U>
  static double test(SameDecl<Sig, &U::f> *);
  template <class U>
  static char test(...);
  static const bool value = sizeof(test<DepNoexceptProv<T>>(0)) == 1;
};
template <class T>
struct UseTargetDepNoexcept : IC<bool, HasTargetDepNoexcept<T>::value> {};
static_assert(!UseTargetDepNoexcept<int>::value);
static_assert(UseTargetDepNoexcept<long>::value);

// 2b. Deduced auto return type (selected for int, failing for long)
template <class T>
struct AutoRetProv {
  static auto f() { return pick_ret(T()); }
};
template <class T>
struct HasTargetAutoRet {
  using Sig = int (*)();
  template <class U>
  static char test(SameDecl<Sig, &U::f> *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<AutoRetProv<T>>(0)) == 1;
};
template <class T>
struct UseTargetAutoRet : IC<bool, HasTargetAutoRet<T>::value> {};
static_assert(UseTargetAutoRet<int>::value);
static_assert(!UseTargetAutoRet<long>::value);

// 2c. Member function template (selected for int, failing for long)
template <class T>
struct FnTmplProv {
  template <class V = T>
  static typename EI<noexcept(probe_fn(declval<V>())), void>::type f();
};
template <class T>
struct HasTargetFnTmpl {
  using Sig = void (*)();
  template <class U>
  static char test(SameDecl<Sig, &U::f> *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<FnTmplProv<T>>(0)) == 1;
};
template <class T>
struct UseTargetFnTmpl : IC<bool, HasTargetFnTmpl<T>::value> {};
static_assert(UseTargetFnTmpl<int>::value);
static_assert(!UseTargetFnTmpl<long>::value);

// 2d. Plain member function overloaded with a member function template
template <class T>
struct PlainPlusTmplProv {
  static void f(int);
  template <class V = T>
  static typename EI<noexcept(probe_fn(declval<V>())), void>::type f();
};
template <class T>
struct HasTargetPlainPlusTmpl {
  using Sig = void (*)();
  template <class U>
  static char test(SameDecl<Sig, &U::f> *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<PlainPlusTmplProv<T>>(0)) == 1;
};
template <class T>
struct UseTargetPlainPlusTmpl : IC<bool, HasTargetPlainPlusTmpl<T>::value> {};
static_assert(UseTargetPlainPlusTmpl<int>::value);
static_assert(!UseTargetPlainPlusTmpl<long>::value);

// 2e. Static data member with deduced auto type
template <class T>
struct StaticVarProv {
  static constexpr auto f = static_cast<decltype(pick_ret(T()))>(0);
};
template <class T>
struct HasTargetStaticVar {
  using Sig = const int *;
  template <class U>
  static char test(SameDecl<Sig, &U::f> *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<StaticVarProv<T>>(0)) == 1;
};
template <class T>
struct UseTargetStaticVar : IC<bool, HasTargetStaticVar<T>::value> {};
static_assert(UseTargetStaticVar<int>::value);
static_assert(!UseTargetStaticVar<long>::value);

// 2f. Inherited member from a base chosen by a dependent condition
struct BaseNt {
  static void f() noexcept;
};
struct BaseThrow {
  static void f();
};
template <class T>
struct InheritedProv : CondT<noexcept(WrapCtor<T>()), BaseNt, BaseThrow>::type {};
template <class T>
struct HasTargetInherited {
  using Sig = void (*)() noexcept;
  template <class U>
  static char test(SameDecl<Sig, &U::f> *);
  template <class U>
  static double test(...);
  static const bool value = sizeof(test<InheritedProv<T>>(0)) == 1;
};
template <class T>
struct UseTargetInherited : IC<bool, HasTargetInherited<T>::value> {};
static_assert(UseTargetInherited<int>::value);
static_assert(!UseTargetInherited<long>::value);
