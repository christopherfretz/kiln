// When the first dependent lookup in a function template signature fails,
// later lookups are short-circuited and only the reached lookup is recorded.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: failed-deduction-short-circuit.refs

struct Neither {};
struct OnlyFirst {
  using first = int;
};

template<class T> int check(T, typename T::first * = nullptr, typename T::second * = nullptr) {
  return 1;
}
long check(...) { return 0; }

int use() { return check(Neither{}) + check(OnlyFirst{}); }
static_assert(__is_same(decltype(check(Neither{})), long));
static_assert(__is_same(decltype(check(OnlyFirst{})), long));
