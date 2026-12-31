// [temp.inst]/5: a member template of the partial specialization gets
// the element type from its enclosing class template's argument list.
//@ expect: compile-ok
//@ std: c++23
//@ skip(clang): clang checks the assertion at the earlier reference
template<class T> struct D;
template<class T> struct D<T[]> {
  template<class U> constexpr void operator()(U* p) const {
    static_assert(sizeof(T) > 0);
    delete[] p;
  }
};
struct P;
void f(P* p) { D<P[]>()(p); }
struct P {};
