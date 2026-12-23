// [basic.def.odr]/10, [expr.const]/21: a function or variable that is
// needed for constant evaluation in a braced-init-list in an unevaluated
// operand is instantiated but not odr-used, so nothing is emitted for it
// but the dynamic initialization of `St<8>::o` (WP-5599).
//@ expect: ir
//@ std: c++20
template <int N> constexpr int fn() { return N; }
template <int N> int nc() { return N; }
template <int N> struct CT {
  int x;
  constexpr CT(int v) : x(v) {}
  constexpr CT(const CT &o) : x(o.x) {}
  constexpr operator int() const { return 3; }
  constexpr int m() const { return fn<N + 100>(); }
};
struct Inh : CT<1> { using CT<1>::CT; };
struct Eq { int a; constexpr bool operator==(const Eq &) const = default; };
struct Ho { CT<2> c{1}; int d = fn<50>(); };
template <int N> constexpr int var = N;
template <int N> inline int dyn = nc<N>();
template <int N> struct St { static constexpr int k = N; static const int o; };
template <int N> const int St<N>::o = nc<N>();
struct A { int x; };
struct FP { int (*p)(int); };
Ho h;

template <class T> int tmpl() {
  return sizeof(int{fn<sizeof(T)>()}) + sizeof(char{int(CT<sizeof(T) + 10>(1))}) +
         sizeof(char{var<sizeof(T)>});
}
int main() {
  int r = sizeof(int{fn<1>()}) + sizeof(int{Inh(1).x});
  r += sizeof(int{Eq{1} == Eq{2}}) + sizeof(int{Ho(h).d}) + sizeof(int{Ho{}.d});
  r += sizeof(char{var<5>}) + sizeof(int{dyn<6>});
  r += sizeof(int{St<7>::k}) + sizeof(int{St<8>::o});
  r += sizeof(A{CT<9>(1)}) + sizeof(int{CT<3>(1).m()});
  r += sizeof(int{[](auto x) { return x; }(1)});
  r += sizeof(FP{[](int x) { return x; }}) + sizeof(FP{[](auto x) { return x; }});
  return r + tmpl<long>();
}
