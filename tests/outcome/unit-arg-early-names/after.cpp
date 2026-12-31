namespace std {
template <class T> constexpr T &&move(T &t) noexcept { return static_cast<T &&>(t); }
}
struct Sem { int bits; };
namespace app {
static constexpr Sem half = {16}, full = {32};
template <const Sem &S> int get() {
  auto same = [](int bits) { return bits; };
  return std::move(same)(S.bits);
}
}
int main() { return app::get<app::half>() + app::get<app::full>() - 48; }
