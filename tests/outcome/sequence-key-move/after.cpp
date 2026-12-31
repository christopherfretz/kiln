template<class T, T... Ns> struct Seq {};
namespace acme {
template<int N> __make_integer_seq<Seq, int, N> pick() { return {}; }
}
int main() { (void)acme::pick<2>(); (void)acme::pick<3>(); }
