// A namespace-qualified declarator enters the nominated namespace before
// its initializer or default argument. A function definition's body and
// a class-qualified declarator keep their written file scope.
//@ std: c++20
//@ expect: run
//@ stdout: 41 41 41 13 13

namespace legacy {
namespace fs { constexpr int pick(long) { return 13; } }
struct W {
  static const int s;
  template<class T> static constexpr int g(T);
};
template<class T> struct H { static const int v; };
extern const int x;
constexpr int h(int);
}

constexpr int pick(int) { return 41; }
constexpr int legacy::W::s = [] { using namespace fs; return pick(0); }();
template<class T>
constexpr int legacy::H<T>::v = [](auto q) { using namespace fs; return pick(q); }(T{});
template<class T>
constexpr int legacy::W::g(T t) { using namespace fs; return pick(t); }
constexpr int legacy::x = [] { using namespace fs; return pick(0); }();
constexpr int legacy::h(int a = [] { using namespace fs; return pick(0); }()) { return a; }

extern "C" int printf(const char*, ...);
int main() {
  printf("%d %d %d %d %d\n", legacy::W::s, legacy::H<int>::v, legacy::W::g(0),
         legacy::x, legacy::h());
}
