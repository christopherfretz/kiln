template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    int nf();
    static int sd;
    static int sd0;
  };
  template <class U> int mt();
  template <> int mt<int>();
};
