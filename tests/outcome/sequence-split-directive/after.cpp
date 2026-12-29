namespace n {
template<int> int t() { return 1; }
int g() { return t<0>(); }
}
namespace n {
template int t<0>();
}
