export module q;
export struct Y { char c[1]; };
export struct Z { char c[2]; };
export template <class O> struct M {
  template <class T, bool B = requires { requires sizeof(T) == 2; }> static int h(T) { return B; }
};
export using MY = M<Y>;
export inline int inst() { return sizeof(MY); }
