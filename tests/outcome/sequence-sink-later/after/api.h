template<class T> static constexpr int f(T x) { return x; }
namespace app {
enum Mode { A = f(2) };
} namespace lib { class Sink; } namespace app {
}
