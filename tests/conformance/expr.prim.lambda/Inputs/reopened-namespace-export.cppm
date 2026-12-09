export module m;

export namespace N {
template <class T = decltype([] { return 1; })> struct A {
  int f() { return T{}(); }
};
} // namespace N

namespace N {
export {
  template <class T> using LA = decltype([] { return 2; });
}
} // namespace N

export template <class U> int tf() { return N::LA<U>{}(); }

export int run() { return N::A<>{}.f() * 10 + tf<int>(); }
