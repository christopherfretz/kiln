export module csom;

export template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    struct OutN;
  };
};

struct O<char>::I<int>::OutN {
  static int on;
  int og();
  virtual int ov();
};

int O<char>::I<int>::OutN::on = 7;
int O<char>::I<int>::OutN::og() { return 8; }
int O<char>::I<int>::OutN::ov() { return 9; }
