template<class T> static constexpr int f(T x) { return x; }
namespace lib {
enum Mode { A = f(2) };
class Sink;
}
