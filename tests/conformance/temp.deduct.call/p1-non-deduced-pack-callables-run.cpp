// [temp.deduct.call]/1: the pack of a non-deduced context
// (p1-non-deduced-pack-conversion.cpp) in every kind of callable: members,
// constructors, class template argument deduction, a generic lambda, a
// friend found by argument-dependent lookup, and calls formed in a template.
//@ std: c++20
//@ expect: run
template <class T> struct Box { using type = int; };
template <class...> struct List {};
struct Conv { operator int *() const { return nullptr; } };
template <class T> constexpr int count = 0;

struct Mem {
  template <class... P> int g(List<P...>, typename Box<P>::type *...) { return 1; }
  int g(...) { return 2; }
  template <class... P> static int s(List<P...>, typename Box<P>::type *...) { return 1; }
  static int s(...) { return 2; }
  template <class... P> int operator()(List<P...>, typename Box<P>::type *...) { return 1; }
  int operator()(...) { return 2; }
};
template <class T> struct Outer {
  template <class... P> int g(T, List<P...>, typename Box<P>::type *...) { return 1; }
  int g(...) { return 2; }
};
struct Ctor {
  int v;
  template <class... P> Ctor(List<P...>, typename Box<P>::type *...) : v(1) {}
  Ctor(...) : v(2) {}
};
template <class... P> struct Cl {
  Cl(List<P...>, typename Box<P>::type *...) {}
};
template <class... P> constexpr int count<Cl<P...>> = sizeof...(P);
template <class... P> struct Guided {
  Guided(...) {}
};
template <class... P> Guided(List<P...>, typename Box<P>::type *...) -> Guided<P...>;
Guided(...) -> Guided<char>;
template <class... P> constexpr int count<Guided<P...>> = sizeof...(P);
template <class... Q> using Alias = Cl<int, Q...>;
namespace n {
struct Q {
  template <class... P> friend int adl(Q, List<P...>, typename Box<P>::type *...) { return 1; }
  friend int adl(...) { return 2; }
};
} // namespace n
template <class... P> int g(List<P...>, typename Box<P>::type *...) { return 1; }
int g(...) { return 2; }
template <class... P> int ab(List<P...>, auto, typename Box<P>::type *...) { return 1; }
int ab(...) { return 2; }
template <class T> int inside(T x) {
  return g(List<T>(), nullptr) * 10 + g(List<T>(), x);
}
template <class... P> constexpr int ce(List<P...>, typename Box<P>::type *...) { return 1; }
constexpr int ce(...) { return 2; }
static_assert(ce(List<int>(), nullptr) == 1);

int main() {
  using L = List<int, long>;
  Conv c;
  if (Mem().g(L(), nullptr, c) != 1) return 1;
  if (Mem::s(L(), nullptr, c) != 1) return 2;
  if (Mem()(L(), nullptr, c) != 1) return 3;
  if (Outer<int>().g(1, L(), nullptr, c) != 1) return 4;
  if (Ctor(L(), nullptr, c).v != 1) return 5;
  if (Ctor{L(), nullptr, c}.v != 1) return 6;
  Cl cl(L(), nullptr, c);
  if (count<decltype(cl)> != 2) return 7;
  Guided gd(L(), nullptr, c);
  if (count<decltype(gd)> != 2) return 8;
  Alias al(L(), nullptr, c);
  if (count<decltype(al)> != 2) return 9;
  auto lam = []<class... P>(List<P...>, typename Box<P>::type *...) { return sizeof...(P); };
  if (lam(L(), nullptr, c) != 2) return 10;
  if (adl(n::Q(), L(), nullptr, c) != 1) return 11;
  if (ab(L(), 1, nullptr, c) != 1) return 12;
  if (inside(1) != 12) return 13;
  if (Mem().g(L(), nullptr) != 2) return 14;
  if (Ctor(L(), nullptr, c, c).v != 2) return 15;
  return 0;
}
