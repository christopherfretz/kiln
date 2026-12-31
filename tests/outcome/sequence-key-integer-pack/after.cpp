template<unsigned long...> struct Seq {};
template<unsigned long N> Seq<__integer_pack(N)...> pick() { return {}; }
int main() { (void)pick<3>(); }
