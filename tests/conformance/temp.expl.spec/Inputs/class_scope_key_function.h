template <class T> struct O {
  template <class U> struct I {
    virtual ~I() {}
  };
  template <> struct I<int> {
    virtual int kf();
    virtual int inl() { return 2; }
  };
};

int use_in_def_tu();
