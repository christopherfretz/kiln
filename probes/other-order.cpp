struct Y { using x = int; };
template <bool B> struct Select { using type = int; };
template <bool B> using Sel = typename Select<B>::type;
template <class O> struct M {
  template <class T> struct G {
    T t;
    Sel<requires { typename O::x; requires sizeof(T) == 1; }> s;
  };
};
M<Y>::G<long> g{1L, 1};
