// [dcl.fct.default]/4, [temp.inst]/12 (WP-4063): an out-of-line
// specialization of a constructor inherits its declaration's defaults.
//@ expect: run
//@ args: -std=c++20

template<class F> constexpr int call(F f) { return f(); }
template<class T> struct C {
  int value;
  C(int x = call([] { return 1; }));
};
template<> inline C<int>::C(int x) : value(x + call([] { return 10; })) {}

template<class T> struct Explicit {
  int value;
  explicit Explicit(int x = 1, int y = sizeof(T));
};
template<> inline Explicit<char>::Explicit(int x, int y) : value(x * 10 + y) {}
static_assert(!__is_convertible(int, Explicit<char>));

template<class T> struct Split {
  int value;
  Split(int x = sizeof(T), int y = 20);
};
static_assert(sizeof(Split<char>) == sizeof(int));
template<> Split<char>::Split(int, int);
Split<char> before_definition() { return Split<char>{}; }
template<> Split<char>::Split(int x, int y) : value(x + y) {}

template<class T> struct Outer {
  template<class U> struct Inner {
    int value;
    Inner(int x = sizeof(T) + sizeof(U));
  };
};
template<> template<> Outer<char>::Inner<int>::Inner(int x) : value(x + 4) {}

int main() {
  if (C<int>{}.value != 11 || C<int>{2}.value != 12)
    return 1;
  if (Explicit<char>{}.value != 11 || Explicit<char>{2}.value != 21)
    return 2;
  if (before_definition().value != 21 || Split<char>{}.value != 21)
    return 3;
  if (Outer<char>::Inner<int>{}.value != 5 + sizeof(int))
    return 4;
}
