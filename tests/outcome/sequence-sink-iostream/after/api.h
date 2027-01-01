#include <iostream>
template<class T> static constexpr int f(T x) { return x; }
namespace app {
} namespace lib { class Sink; } namespace app {
enum Mode { A = f(2) };
}
