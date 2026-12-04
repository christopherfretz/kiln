// Deliberate WP-4263 §2.4 D5 departure: implicit complete-object constructor of
// a class with virtual bases first called in a dynamic initializer of a tagged
// variable template specialization.
//   clang 19 & 22: `_ZN3DerIZZ3recIiEivENUt_1gEvE1NEC1Ev` (`Ut_`)
//   kiln:          `_ZN3DerIZZ3recIiEivEN1L1gEvE1NEC1Ev` (`1L`, implicit special member not eligible)
//@ expect: ir
//@ std: c++20
//@ xfail(kiln): WP-4263 §2.4 D5 permanent deliberate departure (kiln emits _ZN3DerIZZ3recIiEivEN1L1gEvE1NEC1Ev, clang emits _ZN3DerIZZ3recIiEivENUt_1gEvE1NEC1Ev)

struct VB {
  int x = 1;
};
template <class T> struct Der : virtual VB {};
template <class T> Der<T> vder = Der<T>{};

template <class T> int rec() {
  typedef struct {
    int g() {
      struct N {};
      return vder<N>.x;
    }
  } L;
  return L{}.g();
}

int main() { return rec<int>(); }
