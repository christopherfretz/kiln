// [temp.local]
//@ expect: compile-ok
//@ strict-diags
//@ skip(clang): clang diagnoses the inherited names as ambiguous

template<class T> struct V { V() {} };
struct L : V<int> {};
struct R : V<long> {};
template<template<class> class C> struct Use {};
struct D : L, R { Use<V> u; };
