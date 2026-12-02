namespace ns {
template <class T> using A = decltype([] { return 3; });
template <class T> decltype([] { return 10; }) vt1{};
} // namespace ns
int one() { return ns::A<int>{}(); }
inline int one_inline() { return ns::A<int>{}(); }
int one_inline_call() { return one_inline(); }
int one_vt() { return ns::vt1<int>(); }
