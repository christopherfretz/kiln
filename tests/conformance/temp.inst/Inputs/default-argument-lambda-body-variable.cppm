// [temp.inst]/8 (WP-6492): what the body of a lambda in a default argument names,
// in a precompiled header or a module interface: see
// default-argument-lambda-body-variable-run.cpp.
export module default_argument_lambda_body;
export {
inline int started[8];
inline int start(int i) {
  ++started[i];
  return i;
}
template <int N> int v = start(N);
template <int *P> struct A { int x = 1; };
inline int abbreviated(auto, int i = [] { return A<&v<1>>{}.x; }()) { return i; }
inline int never(auto, int i = [] { return v<2>; }()) { return i; }
inline int lambda() {
  return [](auto, int i = [] { return A<&v<3>>{}.x; }()) { return i; }(0);
}
template <class T> int written(T, int i = [] { return A<&v<4>>{}.x; }()) { return i; }
}
