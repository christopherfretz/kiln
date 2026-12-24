struct Y { char c[1]; };
struct Z { char c[2]; };
template <bool B> struct V { static constexpr bool v = B; };
template <class O> struct M {
  template <class T> using A = V<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
};
