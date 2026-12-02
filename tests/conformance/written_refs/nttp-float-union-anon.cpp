// Written-reference table (spec/ast.md §9.3, §18.9): floating-point non-type
// template arguments print losslessly with shortest round-trip digits and
// type suffix (WP-3883), and union values with anonymous struct/union active
// members print `.<anon N> = ...` by field index rather than `. = ...`
// (WP-3884), so distinct specializations never collide in emitted names.
//@ written-refs: nttp-float-union-anon.refs
//@ std: c++20
struct F { double d; };
union U {
  struct { int x; int y; };
  struct { int p; int q; };
  struct { int r; int s; };
  int named;
  constexpr U(int v, int) : x(v), y(0) {}
  constexpr U(int v, int, int) : p(v), q(0) {}
  constexpr U(int v, int, int, int) : r(v), s(0) {}
  constexpr U(int v) : named(v) {}
};
union U2 {
  union {
    struct { int a; };
    struct { int b; };
  };
  int z;
  constexpr U2(int v, int) : a(v) {}
  constexpr U2(int v, int, int) : b(v) {}
  constexpr U2(int v) : z(v) {}
};
template <class T> void sink(T);
template <auto V> void ei() { sink(V); }
template void ei<1.0>();
template void ei<1.0000000000000002>();
template void ei<1.0f>();
template void ei<1.0000001f>();
template void ei<1.0L>();
template void ei<0.0>();
template void ei<-0.0>();
template void ei<__builtin_inf()>();
template void ei<__builtin_inff()>();
template void ei<__builtin_nan("")>();
template void ei<__builtin_nan("1")>();
template void ei<F{0.1}>();
template void ei<F{0.10000000000000002}>();
template void ei<U(1, 0)>();
template void ei<U(1, 0, 0)>();
template void ei<U(1, 0, 0, 0)>();
template void ei<U(1)>();
template void ei<U2(1, 0)>();
template void ei<U2(1, 0, 0)>();
template void ei<U2(1)>();
