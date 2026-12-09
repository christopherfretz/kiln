// [dcl.attr.deprecated]/4, [temp.alias], [temp.res.dep] (WP-4849):
// dependent template-ids naming a [[deprecated]] member alias template or
// member class template warn on non-suppressed uses, stay silent in
// [[deprecated]] contexts and discarded SFINAE candidates, and re-warn on
// repeated uses even after an earlier suppressed use.
//@ expect: compile-ok
//@ strict-diags
//@ diag: 67:19 warning "'AT' is deprecated: at"
//@ diag: 44:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 67:19 warning "'AT' is deprecated: at"
//@ diag: 44:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 67:19 warning "'AT' is deprecated: at"
//@ diag: 44:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 68:19 warning "'AT' is deprecated: at"
//@ diag: 44:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 70:28 warning "'AT' is deprecated: at"
//@ diag: 44:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 71:19 warning "'AT' is deprecated: inner"
//@ diag: 52:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 72:19 warning "'QualAT' is deprecated: qat"
//@ diag: 45:36 note "'QualAT' has been explicitly marked deprecated here"
//@ diag: 73:19 warning "'MA' is deprecated: ma"
//@ diag: 59:32 note "'MA' has been explicitly marked deprecated here"
//@ diag: 74:36 warning "'TopAT' is deprecated: top_at"
//@ diag: 62:33 note "'TopAT' has been explicitly marked deprecated here"
//@ diag: 74:36 warning "'TopC<int>' is deprecated: top_c"
//@ diag: 63:28 note "'TopC<int>' has been explicitly marked deprecated here"
//@ diag: 75:19 warning "'C<int>' is deprecated: c"
//@ diag: 46:30 note "'C<int>' has been explicitly marked deprecated here"
//@ diag: 76:28 warning "'Spec<char>' is deprecated: expl"
//@ diag: 49:21 note "'Spec<char>' has been explicitly marked deprecated here"
//@ diag: 67:19 warning "'AT' is deprecated: at"
//@ diag: 44:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 67:19 warning "'AT' is deprecated: at"
//@ diag: 44:32 note "'AT' has been explicitly marked deprecated here"
//@ diag: 97:56 warning "'C<int>' is deprecated: c"
//@ diag: 98:22 note "in instantiation of function template specialization 'fn_cls<S>' requested here"
//@ diag: 46:30 note "'C<int>' has been explicitly marked deprecated here"

struct Leaf {
  using type = int;
};
struct S {
  template<class U> using AT [[deprecated("at")]] = U;
  template<class U> using QualAT [[deprecated("qat")]] = Leaf;
  template<class U> struct [[deprecated("c")]] C {};
  template<class U> struct Spec {};
};
template<> struct [[deprecated("expl")]] S::Spec<char> {};

struct Inner {
  template<class U> using AT [[deprecated("inner")]] = U;
};
struct Outer {
  template<class V> using I = Inner;
};

template<class T> struct Box {
  template<class U> using MA [[deprecated("ma")]] = U;
};

template<class U> using TopAT [[deprecated("top_at")]] = U;
template<class U> struct [[deprecated("top_c")]] TopC {};

using S2 = S;

template<class T> using Aat = typename T::template AT<int>;
template<class T> using A1 = typename T::template AT<int>;
template<class T> using A2 = A1<T>;
template<class T, class U> using Adep = typename T::template AT<U>;
template<class T> using Achain = typename T::template I<int>::template AT<int>;
template<class T> using Aqual = typename T::template QualAT<int>::type;
template<class T> using Bma = typename Box<T>::template MA<int>;
template<template<class> class TT> using Use = TT<int>;
template<class T> using Ac = typename T::template C<int>;
template<class T, class U> using Aspec = typename T::template Spec<U>;

// Basic, repeated, and typedef-sugared uses of dependent member alias template.
Aat<S> at1;
Aat<S> at2;
Aat<S2> at3;

// Nested alias templates, dependent arguments, chained members, qualifier use,
// member alias template of a class template, and template-template parameters.
A2<S> nested;
Adep<S, double> dep_arg;
Achain<Outer> chained;
Aqual<S> qual_use;
Bma<int> box_member;
Use<TopAT> ttp_alias;
Use<TopC> ttp_class;

// Member class template and explicit specialization through dependent template-id.
Ac<S> cls_alias;
Aspec<S, int> cls_spec_ok;
Aspec<S, char> cls_spec_depr;
template<class T> void fn_cls() { typename T::template C<int> y; (void)y; }
void call_fn_cls() { fn_cls<S>(); }

// Suppressed warnings inside [[deprecated]] contexts.
[[deprecated]] Aat<S> sup_var;
[[deprecated]] Ac<S> sup_cls;
[[deprecated]] void sup_fn() {
  Aat<S> x;
  (void)x;
}
template<class T> [[deprecated]] void sup_ft() {
  typename T::template AT<int> x;
  (void)x;
}
[[deprecated]] void call_sup_ft() { sup_ft<S>(); }
struct [[deprecated]] SupClass {
  Aat<S> m;
};
struct Holder {
  [[deprecated]] Aat<S> m_sup;
  Aat<S> m_warn;
};
// Non-suppressed use after an earlier suppressed use must still warn.
Aat<S> after_sup;

// SFINAE contexts: discarded candidates, requires-expressions, and void_t must
// not emit deprecation warnings.
struct No {};

template<class T, class = typename T::template AT<int>, class = typename T::missing>
int sfinae_direct(int) { return 1; }
template<class T>
int sfinae_direct(long) { return 2; }
int res_direct_s = sfinae_direct<S>(0);
int res_direct_no = sfinae_direct<No>(0);

template<class T, class = Aat<T>, class = typename T::missing>
int sfinae_alias(int) { return 1; }
template<class T>
long sfinae_alias(long) { return 2; }
decltype(sfinae_alias<S>(0)) res_alias;

template<bool, class T = void> struct enable_if {};
template<class T> struct enable_if<true, T> { using type = T; };
template<class T>
typename enable_if<false, typename T::template AT<int>>::type sfinae_ei(int) {}
template<class T>
void sfinae_ei(long) {}
void call_sfinae_ei() { sfinae_ei<S>(0); }

template<class T, class = typename T::template C<int>, class = typename T::missing>
int sfinae_cls(int) { return 1; }
template<class T>
long sfinae_cls(long) { return 2; }
decltype(sfinae_cls<S>(0)) res_cls;

template<class T>
concept HasAT = requires { typename T::template AT<int>; };
static_assert(HasAT<S>);
static_assert(!HasAT<No>);

template<class...> using void_t = void;
template<class T, class = void> struct has_at { static constexpr bool v = false; };
template<class T> struct has_at<T, void_t<typename T::template AT<int>>> {
  static constexpr bool v = true;
};
static_assert(has_at<S>::v);
static_assert(!has_at<No>::v);
