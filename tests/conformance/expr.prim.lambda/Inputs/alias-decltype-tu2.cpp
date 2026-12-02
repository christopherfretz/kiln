namespace ns {
template <class T> using B = decltype([] { return 4; });
template <class T> decltype([] { return 20; }) vt2{};
} // namespace ns
int two() { return ns::B<int>{}(); }
inline int two_inline() { return ns::B<int>{}(); }
int two_inline_call() { return two_inline(); }
int two_vt() { return ns::vt2<int>(); }
