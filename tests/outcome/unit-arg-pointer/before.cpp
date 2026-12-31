namespace legacy {
struct Sem { int bits; };
static constexpr Sem sem = {8};
template <const Sem *S> int width() { return S->bits; }
int use() { return width<&sem>(); }
}
