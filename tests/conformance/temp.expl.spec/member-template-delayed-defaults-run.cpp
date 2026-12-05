//@ expect: run
//@ std: c++26
//@ exit: 0

// [temp.expl.spec], [class.mem.general]/7, [temp.inst]/12.
// The match drops an empty parameter pack but still inherits x's default.
struct Pack {
  template<class... Ts> static constexpr int f(int x = sizeof...(Ts), Ts...) {
    return x;
  }
  template<> constexpr int f<>(int x) { return x + 5; }
};
static_assert(Pack::f() == 5);

// A later definition uses the default of the in-class declaration.
struct Out {
  template<class T> static constexpr int f(T, int x = sizeof(T)) { return x; }
  template<> constexpr int f<char>(char, int x);
};
template<> constexpr int Out::f<char>(char, int x) { return x; }
static_assert(Out::f('a') == 1);

// An enclosing class specialization contributes its own argument level.
template<class U> struct Outer {
  template<class T> static constexpr int f(T, int x = sizeof(T) + sizeof(U)) {
    return x;
  }
  template<> constexpr int f<char>(char, int x) { return x; }
};
static_assert(Outer<int>::f('a') == 1 + sizeof(int));
static_assert(Outer<long>::f('a') == 1 + sizeof(long));

int main() {
  return Pack::f() == 5 && Out::f('a') == 1 &&
         Outer<long>::f('a') == 1 + sizeof(long) ? 0 : 1;
}
