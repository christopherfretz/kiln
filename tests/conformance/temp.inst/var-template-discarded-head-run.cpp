//@ expect: run
//@ std: c++20
//@ min-oracle: 22
// WP-5674: [stmt.if]/2: a default template argument of a generic lambda in a
// discarded statement instantiates nothing. clang 19 instantiates it, and so
// does kiln for clang 19.
int made;
struct T { T() { ++made; } };
template<int N> T v;
template<int N> int call() { return (&v<N>, 1); }
int discarded() {
  if constexpr (false) { auto l = []<class U, bool B = (call<1>, true)>(U) {}; }
  return 0;
}
int main() { return discarded() + made; }
