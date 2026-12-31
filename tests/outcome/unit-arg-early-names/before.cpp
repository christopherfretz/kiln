namespace std {
template <class T> constexpr T &&move(T &t) noexcept { return static_cast<T &&>(t); }
}
struct Sem { int bits; };
namespace lib {
static constexpr Sem half = {16}, full = {32};
template <const Sem &S> int get() {
  auto same = [](int bits) { return bits; };
  return std::move(same)(S.bits);
}
}
int main() { return lib::get<lib::half>() + lib::get<lib::full>() - 48; }
