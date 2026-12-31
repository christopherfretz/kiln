// [temp.point]/7: only D checks completeness. The definition of
// Impl, including its non-trivial destructor, follows the first use.
template<class T> struct D {
  constexpr void operator()(T* p) const {
    static_assert(sizeof(T) > 0, "incomplete");
    delete p;
  }
};
template<class T> struct U {
  T* p = nullptr;
  constexpr U() = default;
  constexpr U(decltype(nullptr)) {}
  constexpr ~U() { if (p) D<T>()(p); }
};
struct Impl;
struct Owner { U<Impl> u; Owner() {} ~Owner(); };
template<class T> struct V {
  T* p = nullptr;
  constexpr ~V() { if (p) p->~T(); }
};
struct Item;
struct Set { V<U<Item>> v; Set() {} virtual ~Set(); };
struct Item { int n; };
struct B;
void take(U<B> b = nullptr);
void call() { take(); }
struct B {};
void take(U<B>) {}
int destroyed;
struct Impl { ~Impl() { ++destroyed; } };
Owner::~Owner() = default;
int main() {
  call();
  { Owner o; o.u.p = new Impl; }
  return destroyed != 1;
}
