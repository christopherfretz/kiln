// WP-4588: dependent template-template parameter heads and NTTP types in
// class, variable, alias, and member template argument checks are keyed via
// `SubstKind::NttpType` and delegated to calling keys on both failure and
// success; scope-less `DefaultArgChecking` stays transparent to enclosing keys.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-template-argument-lookup.refs

template<class T> T mk();
int *gq(...);
int gn(...);
long *gq(int);
long *gn(int);

template<int *> struct XP {};
template<class T, template<decltype(gq(mk<T>()))> class TT = XP> struct CP {};
template<class T, template<decltype(gq(mk<T>()))> class TT = XP> constexpr int vp = 0;
template<class T, template<decltype(gq(mk<T>()))> class TT = XP> using AP = int;
template<class T, decltype(gn(mk<T>())) N = 1> struct CN {};
template<class T, decltype(gn(mk<T>())) N = 1> constexpr int vn = 0;

template<template<int *> class> struct XXP {};
template<class T, template<template<decltype(gq(mk<T>()))> class> class TT = XXP> struct NCP {};

template<class T> struct S {
    template<class U, template<decltype(gq(mk<U>()))> class TT = XP> struct MCP {};
    template<class U, template<decltype(gq(mk<U>()))> class TT = XP> static constexpr int mvp = 0;
};

template<class T> concept Good = __is_same(decltype(gn(mk<T>())), int);
struct From {};
template<class T> struct To {
    int x = 0;
    constexpr To(From) requires Good<T> : x(1) {}
};
template<class T, To<T> N = From{}> struct DefCtor {};

template<class T> concept KC = requires { typename CP<T>; };
template<class T> concept KV = requires { vp<T>; };
template<class T> concept KA = requires { typename AP<T>; };
template<class T> concept KNC = requires { typename CN<T>; };
template<class T> concept KNV = requires { vn<T>; };
template<class T> concept KCE = requires { typename CP<T, XP>; };
template<class T> concept KNVE = requires { vn<T, 1>; };
template<class T> concept KNCP = requires { typename NCP<T>; };
template<class T> concept KMCP = requires { typename S<int>::template MCP<T>; };
template<class T> concept KMVP = requires { S<int>::template mvp<T>; };
template<class T> concept KDefCtor = requires { typename DefCtor<T>; };

template<class T, template<int *> class TT = XP> struct CleanC {};
template<class T, int N = 1> constexpr int clean_v = 0;
template<class T, T N = 1> struct PlainFailure {};
template<class T> concept CC = requires { typename CleanC<T>; };
template<class T> concept CV = requires { clean_v<T>; };
template<class T> concept CF = requires { typename PlainFailure<T>; };

static_assert(!KC<int> && !KV<int> && !KA<int> && !KNC<int> && !KNV<int>);
static_assert(!KCE<int> && !KNVE<int> && !KNCP<int> && !KMCP<int> && !KMVP<int>);
static_assert(!KDefCtor<int>);
static_assert(CC<int> && CV<int> && !CF<int *>);
