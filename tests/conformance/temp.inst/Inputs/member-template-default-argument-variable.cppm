// [temp.inst]/8 (WP-6464): variable template specializations that default
// arguments in a precompiled header or a module interface name only as
// template arguments: see member-template-default-argument-variable-run.cpp.
export module default_argument_variable;
export {
inline int started[8];
inline int start(int i) {
  ++started[i];
  return i;
}
template <int N> int v = start(N);
template <int *P> struct A { int x = 1; };
template <int &R> struct Reference { int x = 1; };
struct Member {
  template <class T> int head(int i = A<&v<1>>{}.x) { return i; }
  int abbreviated(auto, int i = Reference<v<2>>{}.x) { return i; }
  int never(auto, int i = A<&v<3>>{}.x) { return i; }
};
inline int lambda() {
  return [](auto, int i = A<&v<4>>{}.x) { return i; }(0);
}
template <class T> int free_function(T, int i = A<&v<5>>{}.x) { return i; }
}
