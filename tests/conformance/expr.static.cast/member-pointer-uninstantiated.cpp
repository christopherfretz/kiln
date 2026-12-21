// [expr.static.cast]/12, [temp.inst]/2: a static_cast between pointers to
// members of a base class and a derived class template specialization that has
// not yet been completed instantiates the derived specialization in both
// directions (derived-to-base upcast and base-to-derived downcast).
//@ expect: run
struct Pad {
  int pad = 10;
};
struct Base {
  int b = 20;
};
template <class T> struct D1 : Pad, Base {
  T extra = 30;
};
template <class T> struct D2 : Pad, Base {
  T extra = 40;
};

// Derived-to-base upcast on an uninstantiated specialization D1<int>.
constexpr int Base::* up(int D1<int>::* pm) { return static_cast<int Base::*>(pm); }

// Base-to-derived downcast on an uninstantiated specialization D2<int>.
constexpr int D2<int>::* down(int Base::* bm) { return static_cast<int D2<int>::*>(bm); }

constexpr int check_constexpr() {
  constexpr int D1<int>::* d1_b = &Base::b;
  constexpr int Base::* b_from_d1 = up(d1_b);
  constexpr int D2<int>::* d2_b = down(&Base::b);
  D1<int> x;
  D2<int> y;
  return (static_cast<Base&>(x).*b_from_d1) + (y.*d2_b);
}
static_assert(check_constexpr() == 40);

int main() {
  int D1<int>::* d1_b = &Base::b;
  int Base::* b_from_d1 = up(d1_b);
  int D2<int>::* d2_b = down(&Base::b);
  int D1<int>::* d1_null = nullptr;
  int Base::* b_null = up(d1_null);
  int D2<int>::* d2_null = down(nullptr);
  D1<int> x;
  D2<int> y;
  if (static_cast<Base&>(x).*b_from_d1 != 20) return 1;
  if (y.*d2_b != 20) return 2;
  if (b_null != nullptr || d2_null != nullptr) return 3;
  return 0;
}
