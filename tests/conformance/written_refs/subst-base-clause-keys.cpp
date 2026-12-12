// [class.derived], [temp.inst]/3, spec/ast.md §18.14 (WP-4986):
// SubstKind::BaseClause keys record the substitution evidence of non-pure
// dependent and pack-expansion base-clauses (value-dependent template
// arguments, decltype bases over calls/member accesses/operators, alias bases,
// nested inheritance chains, partial specializations, and member classes), so
// enclosing substitution keys reading inherited members delegate to the
// BaseClause key(s) instead of charging spurious misses while impure constexpr
// calls inside a base-clause and unkeyable local-class bases stay fail-closed.
//@ expect: compile-ok
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-base-clause-keys.refs

// A1: value-dependent template argument in a base-specifier (sizeof, builtin
// type traits, constant expressions, nested ::value, alias base, nested chain).
template<bool V> struct BoolBase { static constexpr bool value = V; };

template<class T> struct SizeBase : BoolBase<sizeof(T) == sizeof(int)> {};
template<class T, bool = SizeBase<T>::value> struct HoldSize { static constexpr int ok = 1; };

struct Empty {};
struct Final final {};
struct FromInt { FromInt(int); };

template<class T> struct EmptyBase : BoolBase<__is_empty(T)> {};
template<class T> struct FinalBase : BoolBase<__is_final(T)> {};
template<class T> struct CtorBase : BoolBase<__is_constructible(T, int)> {};
template<class T> struct TrivBase : BoolBase<__is_trivially_copyable(T)> {};
template<class T> struct ExprBase : BoolBase<(T(-1) < T(0))> {};

template<class T, bool = EmptyBase<T>::value> struct HoldEmpty {};
template<class T, bool = FinalBase<T>::value> struct HoldFinal {};
template<class T, bool = CtorBase<T>::value> struct HoldCtor {};
template<class T, bool = TrivBase<T>::value> struct HoldTriv {};
template<class T, bool = ExprBase<T>::value> struct HoldExpr {};

// Nested ::value inside a base-specifier.
template<class T> struct NestedValBase : BoolBase<!EmptyBase<T>::value> {};
template<class T, bool = NestedValBase<T>::value> struct HoldNestedVal {};

// Alias template base-specifier.
template<bool V, class A, class B> struct Cond { using type = A; };
template<class A, class B> struct Cond<false, A, B> { using type = B; };
template<bool V, class A, class B> using CondT = typename Cond<V, A, B>::type;
struct TrueTag { static constexpr bool value = true; };
struct FalseTag { static constexpr bool value = false; };
template<class T> struct AliasBase : CondT<sizeof(T) == sizeof(int), TrueTag, FalseTag> {};
template<class T, bool = AliasBase<T>::value> struct HoldAlias {};

// Nested inheritance chain (pure outer inheriting from non-pure middle).
template<class T> struct PureOuter : SizeBase<T> {};
template<class T, bool = PureOuter<T>::value> struct HoldChain {};

// Partial specialization with value-dependent base.
template<class T> struct PartBase : FalseTag {};
template<class T> struct PartBase<T*> : BoolBase<sizeof(T) == sizeof(int)> {};
template<class T, bool = PartBase<T>::value> struct HoldPart {};

// Member class of a class template with value-dependent base.
template<class T> struct OuterOwner {
  struct MemberBase : BoolBase<sizeof(T) == sizeof(int)> {};
};
template<class T, bool = OuterOwner<T>::MemberBase::value> struct HoldMember {};

// A2: decltype base-specifier over function template calls, SFINAE overloads,
// member accesses, and operators.
template<class T> TrueTag pick_direct(int);
template<class T> struct DecltypeDirect : decltype(pick_direct<T>(0)) {};
template<class T, bool = DecltypeDirect<T>::value> struct HoldDecltypeDirect {};

template<class T> auto pick_sfinae(int) -> decltype(T::tag, TrueTag{});
template<class T> FalseTag pick_sfinae(...);
template<class T> struct DecltypeSfinae : decltype(pick_sfinae<T>(0)) {};
template<class T, bool = DecltypeSfinae<T>::value> struct HoldDecltypeSfinae {};
struct HasTag { static constexpr int tag = 1; };
struct NoTag {};

struct OpBox {
  TrueTag m;
  TrueTag operator+(int) const;
};
template<class T> struct DecltypeMember : decltype(T{}.m) {};
template<class T> struct DecltypeOp : decltype(T{} + 1) {};
template<class T, bool = DecltypeMember<T>::value> struct HoldDecltypeMember {};
template<class T, bool = DecltypeOp<T>::value> struct HoldDecltypeOp {};

// Soundness control 1: impure constexpr ADL call inside a base-specifier must
// charge unaccounted-misses=1 on the BaseClause key (delegated from HoldAdl).
namespace adl_ns {
struct S {};
constexpr bool check_adl(S) { return true; }
} // namespace adl_ns
template<class T> constexpr bool call_adl(T x) { return check_adl(x); }
template<class T> struct ImpureAdlBase : BoolBase<call_adl(T{})> {};
template<class T, bool = ImpureAdlBase<T>::value> struct HoldAdl {};

// Soundness control 2: warm instantiation before the dependent lookup.
SizeBase<int> warm_size;
DecltypeSfinae<HasTag> warm_sfinae;

HoldSize<int> hs;
HoldEmpty<Empty> he;
HoldFinal<Final> hf;
HoldCtor<FromInt> hc;
HoldTriv<Empty> ht;
HoldExpr<int> hx;
HoldNestedVal<Final> hnv;
HoldAlias<int> ha;
HoldChain<int> hch;
HoldPart<int*> hp;
HoldMember<int> hm;
HoldDecltypeDirect<int> hdd;
HoldDecltypeSfinae<HasTag> hds1;
HoldDecltypeSfinae<NoTag> hds2;
HoldDecltypeMember<OpBox> hdm;
HoldDecltypeOp<OpBox> hdo;
HoldAdl<adl_ns::S> hadl;
