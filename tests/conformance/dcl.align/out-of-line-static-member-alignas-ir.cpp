// [dcl.align], [temp.inst]/4: the out-of-line definition's alignment
// operands can increase the alignment of ordinary static data members.
//@ std: c++20
//@ expect: ir

struct alignas(32) Wide { char c; };
template<class T> struct C {
  using Type = Wide;
  static constexpr int Boundary = 32;
  static int size, type, expr;
};

template<class T> alignas(sizeof(typename C<T>::Type)) int C<T>::size;
template<class T> alignas(typename C<T>::Type) int C<T>::type;
template<class T> alignas(C<T>::Boundary) __attribute__((weak)) int C<T>::expr;

int read() { return C<int>::size + C<int>::type + C<int>::expr; }
