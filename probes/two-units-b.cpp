struct Y { char c[1]; }; struct Z { char c[2]; };
template <bool B> struct V { static constexpr bool v = B; };
template <class O> struct M {
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
};
template <class T> int h(typename M<Z>::template A<T> *) { return 2; }
int from_y(); int main() { return from_y() * 10 + h<Z>((V<false> *)nullptr); }
