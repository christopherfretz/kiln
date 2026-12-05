// Deliberate WP-4263 §2.4 D6 departure: a local class `M` inside a lambda in a
// default member initializer of `L` requests `take(this)` from `M::m`, and a
// later default member initializer of `L` requests `take(this)` directly.
// `M::m` is a local method seeded with `L`'s window, so it is never pinned and
// gets `Ut_` as in clang (`_ZZZ3recIiEivENKUt_UlvE_clEvEN1M1mEPS0_`); the only
// difference is `take<L*>`, which the second initializer pins:
//   clang 19 & 22: `_Z4takeIPZ3recIiEivEUt_EiT_` (first request wins, order-dependent)
//   kiln:          `_Z4takeIPZ3recIiEivE1LEiT_` (pin wins, order-independent least fixpoint)
// This is a permanent departure, not later-stage work.
//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-4263 §2.4 D6 permanent deliberate departure, take<L*> only (kiln pin wins -> _Z4takeIPZ3recIiEivE1LEiT_, clang first-request wins -> _Z4takeIPZ3recIiEivEUt_EiT_; M::m matches)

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
