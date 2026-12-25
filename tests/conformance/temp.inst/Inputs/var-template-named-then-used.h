// Entities of var-template-named-then-used-{run,pch-run,header-unit-run}.cpp.
#pragma once
struct D {
  int id;
  D() : id(7) {}
};
struct M {
  template<class T> static T plain;
  template<class T> static T value;
};
template<class T> extern T declared;
// Named before the definitions, never used here.
inline unsigned long size = sizeof(M::plain<D>) + sizeof(M::value<D>) + sizeof(declared<D>);
template<class T> T M::plain;
template<class T> T M::value = T();
template<class T> T declared = T();
