namespace legacy {
struct Sem { int bits; };
struct C { static constexpr Sem sem = {8}; };
static int half(int x) { return x / 2; }
template <const Sem &S> int width() { return S.bits; }
template <int (*F)(int)> int apply() { return F(8); }
template <int Sem::*M> int read() { return C::sem.*M; }
int use() { return width<C::sem>() + apply<half>() + read<&Sem::bits>(); }
}
