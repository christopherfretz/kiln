// Interface unit for class-scope-key-fn-mod-O2-run.cpp (WP-4056):
// Class-scope explicit specialization with an out-of-class key function,
// non-virtual out-of-class member function, and static data member defined
// in the module interface unit.
export module cskfm;

export template <class T> struct O {
  template <class U> struct I {};
  template <> struct I<int> {
    virtual int kf();
    virtual int inl() { return 2; }
    int nf();
    static int sd;
  };
};

int O<int>::I<int>::kf() { return 10; }
int O<int>::I<int>::nf() { return 20; }
int O<int>::I<int>::sd = 30;
