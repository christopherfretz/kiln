// Deliberate WP-4263 §2.4 D3 departure: non-generic lambda called inside a
// dynamic initializer of a tagged variable template specialization.
//   clang 19 & 22: `_ZNK4vlamIZZ3recIiEivENUt_1gEvE1NEMUlvE_clEv` (`Ut_`)
//   kiln:          `_ZNK4vlamIZZ3recIiEivEN1L1gEvE1NEMUlvE_clEv` (`1L`, non-generic lambda not eligible; optional Stage 4)
//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-4263 §2.4 D3 deliberate departure, optional Stage 4 (kiln emits _ZNK4vlamIZZ3recIiEivEN1L1gEvE1NEMUlvE_clEv, clang emits _ZNK4vlamIZZ3recIiEivENUt_1gEvE1NEMUlvE_clEv)

extern int ext();
template <class T> int vlam = []() { return ext(); }();

template <class T> int rec() {
  typedef struct {
    int g() {
      struct N {};
      return vlam<N>;
    }
  } L;
  return L{}.g();
}

int entry() { return rec<int>(); }
