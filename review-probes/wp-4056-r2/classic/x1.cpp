template <class T> struct O {
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { return 2; }
};
extern template struct O<unsigned>;
int main() { O<unsigned> o; return o.mt<int>() == 2 ? 0 : 1; }
