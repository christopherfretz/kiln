// [temp.point]/7, [temp.inst]/5: fixed results can wait for the
// definition. A constant use after completion can also force one.
//@ expect: run
//@ std: c++20
//@ skip(clang): clang 19 and 22 diagnose sizeof at the earlier use
struct P;
template<class T> struct W {
  constexpr W() { (void)sizeof(T); }
  constexpr ~W() { (void)sizeof(T); }
  static constexpr int size() { return sizeof(T); }
  struct Nested { static constexpr int read() { return sizeof(T); } };
};
struct X { W<P> w; X(); ~X(); };
X::X() = default;
X::~X() = default;
template<class... T> constexpr int sum() { return (sizeof(T) + ...); }
int early() { X x; return W<P>::size(); }
int nested() { return W<P>::Nested::read(); }
int array_size() { return sum<char, const P[2]>(); }
struct P { char bytes[3]; };
static_assert(W<P>::size() == 3);

// The container's argument has a defined primary. Only the element
// destructor waits for Item, even when reached through the container.
struct Item;
template<class T> struct Ptr {
  constexpr ~Ptr() { (void)sizeof(T); }
};
template<class E> struct Container {
  E *p = nullptr;
  constexpr ~Container() { if (p) p->~E(); }
};
struct Set {
  Container<Ptr<Item>> elements;
  Set() {}
  virtual ~Set();
};
struct Item {};
Set::~Set() = default;

int main() {
  Set s;
  return early() + nested() + array_size() != 13;
}
