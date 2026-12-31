// [temp.arg.template] Both paths name the same template.
//@ expect: compile-ok
//@ requires: clang>=22
//@ strict-diags

namespace a {
  template<class> concept K = true;
  template<class> constexpr int V = 1;
}
namespace b { using namespace a; }
using namespace b;
using namespace a;
template<template<class> concept C = K, template<class> auto X = V>
struct Use {};
Use<K, V> u;
Use<> v;
