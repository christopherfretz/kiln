template <class T> struct O {
  template <class U> int mt() { return 1; }
  template <> int mt<int>() {
    static int s = 2;
    return s;
  }
  template <> constexpr int mt<long>() { return 3; }
  template <class U> struct I {
    int g() { return 0; }
  };
  template <> struct I<int> {
    int k() { return 5; }
    virtual int vf() { return 10; }
  };
};

template <class T> struct Q {
  template <class U> static constexpr int v = 1;
  template <> constexpr int v<int> = 2;
  template <class U> static inline int iv = 1;
  template <> inline int iv<int> = 5;
};
