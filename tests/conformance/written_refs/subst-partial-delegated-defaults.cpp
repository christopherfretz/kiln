// The partial head accounts for delegated substitutions through child keys.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-partial-delegated-defaults.refs

template<class...> using V = void;
struct Agg { int a; };
namespace n {
struct S {
  static constexpr int k = 0;
  static constexpr bool value = false;
  struct X { template<class> struct Z {}; };
};
}

template<class T, class = void> struct Designator;
template<class T> struct Designator<T, V<decltype(Agg{.a = T::k})>> {};
Designator<n::S> designator;

template<template<class> class TT, class = TT<int>> struct FD { using type = void; };
template<class T, class = void> struct TemplateDefault;
template<class T> struct TemplateDefault<T, typename FD<T::X::template Z>::type> {};
TemplateDefault<n::S> template_default;

template<class> struct F { using type = void; };
template<class U> using A = typename F<typename U::X>::type;
template<class T, class = void> struct Alias;
template<class T> struct Alias<T, A<T>> {};
Alias<n::S> alias;

template<bool, class T = void> struct Enable {};
template<class T> struct Enable<true, T> { using type = T; };
template<bool B, class T = void> using EnableIf = typename Enable<B, T>::type;

// __disjunction_impl: dependent enable_if condition inside an alias RHS.
template<class Flag, class = typename Enable<!bool(Flag::value)>::type>
struct Choose { using type = void; };
template<class Flag> using Disjunction = typename Choose<Flag>::type;
template<class T, class = void> struct CheckDisjunction;
template<class T> struct CheckDisjunction<T, Disjunction<T>> {};
CheckDisjunction<n::S> disjunction;

// __detector: a template-template argument is applied inside a void alias.
template<class T> using Member = typename T::X;
template<class T, class = void, template<class> class Op = Member> struct Detector;
template<class T, template<class> class Op> struct Detector<T, V<Op<T>>, Op> {};
Detector<n::S> detector;

// format_provider: conversion of a dependent condition supplies the alias args.
template<class T, class = void> struct FormatProvider;
template<class T> struct FormatProvider<T, EnableIf<!bool(T::value)>> {};
FormatProvider<n::S> formatter;

// add_const_past_pointer: the name reached through a pointer partial.
template<class T> using AddConst = typename T::X const;
template<class T, class = void> struct ThroughPointer;
template<class T> struct ThroughPointer<T*, V<AddConst<T>>> {};
ThroughPointer<n::S*> pointer;

// ErrorHandlerTraits: a dependent class default occurs inside a function type.
template<class T, class = typename T::X> struct Ptr;
template<class T, class U> struct Ptr { using tag = U; };
template<class T> using Error = int;
template<class Fn> struct Handler;
template<class T> struct Handler<Error<T>(&)(Ptr<T>)> {};
Handler<int(&)(Ptr<n::S>)> handler;
