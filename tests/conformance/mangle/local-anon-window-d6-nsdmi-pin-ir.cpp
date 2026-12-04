// Deliberate WP-4263 §2.4 D6 departure: local class inside a lambda in a
// default member initializer of `L` requesting `take(this)` before a later
// default member initializer of `L` also requests `take(this)`.
//   clang 19 & 22: `_Z4takeIPZ3recIiEivEUt_EiT_` (first request wins, order-dependent)
//   kiln:          `_Z4takeIPZ3recIiEivE1LEiT_` (pin wins, order-independent least fixpoint)
//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-4263 §2.4 D6 deliberate departure (kiln pin wins -> _Z4takeIPZ3recIiEivE1LEiT_, clang first-request wins -> _Z4takeIPZ3recIiEivEUt_EiT_)

template <class T> int take(T) { return 1; }

template <class T> int rec() {
  typedef struct {
    int a = [this]() {
      struct M {
        int m(decltype(this) p) { return take(p); }
      };
      return M{}.m(this);
    }();
    int b = take(this);
    int g() { return a + b; }
  } L;
  L l;
  return l.g();
}

int main() { return rec<int>(); }
