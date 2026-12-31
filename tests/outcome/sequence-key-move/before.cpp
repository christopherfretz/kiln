template<class T, T... Ns> struct Seq {};
namespace legacy {
template<int N> __make_integer_seq<Seq, int, N> pick() { return {}; }
}
int main() { (void)legacy::pick<2>(); (void)legacy::pick<3>(); }
