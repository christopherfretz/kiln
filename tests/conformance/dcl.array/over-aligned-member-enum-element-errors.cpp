// [dcl.array]/1: a member enumeration of a class template whose own definition has
// `aligned` is no element type, with a dependent and with a variable bound: the
// check is made at the instantiation also for its fixed underlying type (WP-6345).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 11 error "size of array element of type 'I' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 12 error "size of array element of type 'I' (1 bytes) isn't a multiple of its alignment (8 bytes)"
//@ diag: 13 error "size of array element of type 'I' (1 bytes) isn't a multiple of its alignment (8 bytes)"
template <class T> struct O {
  enum __attribute__((aligned(8))) I : char { X };
  template <int N> static int f() { return sizeof(I[N]); }
  static int g(int n) { return sizeof(I[n]); }
  static void h(int n) { delete[] new I[n]; }
};
int a = O<int>::f<3>();
int b = O<int>::g(3);
void c() { O<int>::h(3); }
