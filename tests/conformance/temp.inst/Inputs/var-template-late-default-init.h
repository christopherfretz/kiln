// WP-5674: a header whose static data member templates are used before their
// definitions, which have no initializer.
#pragma once
inline int made, gone;
struct D { int id; D() : id(7) { ++made; } ~D() { ++gone; } };
struct M {
  template<class T> static T m;
  template<class T> static T u[];
  template<class T> static T p;
  template<class T> static T p<T *>;
  template<class T> static T named;
};
template<class U> struct S { static U s; };
inline int use() { return M::m<D>.id++ + M::u<D>[2].id++ + M::p<D *>.id++ + S<D>::s.id++; }
unsigned long inline size = sizeof(M::named<D>);
template<class T> T M::m;
template<class T> T M::u[3];
template<class T> T M::p<T *>;
template<class T> T M::named;
template<class U> U S<U>::s;
