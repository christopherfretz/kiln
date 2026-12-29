namespace n {
template<int> int t() { return 1; }
int g() { return t<0>(); }
template int t<0>();
}
