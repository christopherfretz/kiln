// [basic.lookup.qual]
//@ expect: compile-ok
//@ strict-diags

namespace a { template<class> struct Box {}; }
template<class> struct Box {};
using namespace a;
template<template<class> class C> struct Use {};
Use<a::Box> u;
Use<::Box> w;
