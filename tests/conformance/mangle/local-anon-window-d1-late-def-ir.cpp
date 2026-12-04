// Deliberate WP-4263 §2.4 D1 departure: template `take` defined AFTER the
// unnamed local class window runs.
//   clang 19 & 22: `_Z4takeIZ3recIiEDavE1LEiT_` (`1L` here, `Ut_` in a TU that
//                  defines `take` earlier — TU-order-dependent ODR break)
//   kiln:          `_Z4takeIZ3recIiEDavEUt_EiT_` (`Ut_` always — order-independent)
//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-4263 §2.4 D1 permanent deliberate order-independent departure (kiln emits _Z4takeIZ3recIiEDavEUt_EiT_, clang emits _Z4takeIZ3recIiEDavE1LEiT_)

template <class T> int take(T);

template <class T> auto rec() {
  typedef struct {
    int g() { return take(*this); }
  } L;
  return L{}.g();
}

int first() { return rec<int>(); }

template <class T> int take(T) { return 1; }
