struct Sem { int bits; };
namespace app {
static constexpr Sem half = {16};
struct F {
  template <const Sem &S> int get() const;
  int use() const;
};
template <const Sem &S> int F::get() const { return S.bits; }
int F::use() const { return get<half>(); }
}
int main() { return app::F().use() - 16; }
