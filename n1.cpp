template <int> struct Tag {};
template <int N> char ov(Tag<N>, ...);
template <int N> using A = decltype(ov(Tag<N>()));
int s1 = sizeof(A<0>);
int ov(Tag<0>);
int s2 = sizeof(A<0>);
int main() { return s1 * 10 + s2; }
