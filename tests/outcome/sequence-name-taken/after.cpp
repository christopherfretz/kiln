namespace n {
template<int> static constexpr int t() { return 1; }
int a() { return 0; }
} namespace n {
int g() { return t<0>(); }
}
