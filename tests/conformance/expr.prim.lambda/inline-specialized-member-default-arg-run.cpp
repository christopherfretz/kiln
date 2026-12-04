// The inherited default and the explicit specialization's body have
// different closure types even though their signatures match.
//@ expect: run
template<class F> constexpr int call(F f) { return f(); }
template<class U> struct C {
  int f(int x = call([] { return 1; }));
};
template<> inline int C<int>::f(int x) {
  return x + call([] { return 10; });
}
int main() { return C<int>{}.f() == 11 ? 0 : 1; }
