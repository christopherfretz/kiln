// Deliberate WP-4263 §2.4 D2 departure: template `undefd` declared, never
// defined.
//   clang 19 & 22: `_Z6undefdIZZ3recIiEivEN1L1gEvE1NEiT_` (`1L`)
//   kiln:          `_Z6undefdIZZ3recIiEivENUt_1gEvE1NEiT_` (`Ut_`, same request edge; cannot link either way)
//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-4263 §2.4 D2 permanent deliberate departure (kiln emits _Z6undefdIZZ3recIiEivENUt_1gEvE1NEiT_, clang emits _Z6undefdIZZ3recIiEivEN1L1gEvE1NEiT_)

template <class T> int undefd(T);

template <class T> int rec() {
  typedef struct {
    int g() {
      struct N {};
      return undefd(N{});
    }
  } L;
  return L{}.g();
}

int entry() { return rec<int>(); }
