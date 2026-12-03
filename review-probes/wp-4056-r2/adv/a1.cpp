// nested non-template class inside class template, class-scope fn spec; EI after use
template <class T> struct O {
  struct N {
    template <class U> int f() { return 1; }
    template <> int f<int>() { return 2; }
    template <> constexpr int f<char>() { return 3; }
  };
};
int use() { O<long>::N n; return n.f<int>() + n.f<char>() + n.f<short>(); }
template struct O<long>;
