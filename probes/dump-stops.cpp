struct Y { using x = int; };
template <bool B> struct Select { using type = int; };
template <bool B> using Sel = typename Select<B>::type;
template <class O> struct M {
  template <class T> struct G {
    T t;
    Sel<requires { requires sizeof(T) == 1; typename O::x; }> s;
  };
};
M<Y>::G<char> g{'a', 1};
