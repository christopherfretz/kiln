// [basic.link]/6: a block-scope declaration in a template redeclares the
// function of the enclosing namespace, before or after its definition. The
// function is defined as without that declaration; an overload with a
// dependent parameter is another function. The emission query answers the
// same (spec/abi.md "Emission query").
//@ std: c++20
//@ expect: ir
//@ requires: clang>=22
int before();
inline int used();
int overloaded();
int after() { return 1; }
template <class T> int t() {
  int before(), after(), used(), overloaded(T);
  return before() + after() + used() + overloaded(T());
}
template <class T> int never() {
  if constexpr (sizeof(T) == 999) {
    int before();
    return before();
  }
  return 0;
}
int lambda() {
  return [](auto) {
    int before();
    return before();
  }(1);
}
int use() { return t<long>() + never<int>(); }
int before() { return 2; }
inline int used() { return 3; }
int overloaded() { return 4; }
