template<class T, T... Ns> struct Seq {};
namespace app {
template<int N> using Indices = __make_integer_seq<Seq, int, N>;
}
template<int N> app::Indices<N> pick() { return {}; }
int main() { (void)pick<2>(); }
