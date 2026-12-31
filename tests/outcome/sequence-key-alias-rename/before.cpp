template<class T, T... Ns> struct Seq {};
namespace lib {
template<int N> using Indices = __make_integer_seq<Seq, int, N>;
}
template<int N> lib::Indices<N> pick() { return {}; }
int main() { (void)pick<2>(); }
