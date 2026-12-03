// key function of an instantiated class-scope class spec, defined out of class
template <class T> struct O {
  template <class U> struct I { virtual ~I() {} };
  template <> struct I<int> {
    virtual int kf();
    virtual int inl() { return 2; }
  };
};
int O<char>::I<int>::kf() { return 1; }
int use() { O<char>::I<int> a; O<char>::I<int>* p = &a; return p->kf() + p->inl(); }
