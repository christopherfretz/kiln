// other TU of a3: uses O<char>::I<int> without defining the key function
template <class T> struct O {
  template <class U> struct I { virtual ~I() {} };
  template <> struct I<int> {
    virtual int kf();
    virtual int inl() { return 2; }
  };
};
int use();
int main() { O<char>::I<int> a; O<char>::I<int>* p = &a; return p->kf() + p->inl() + use() == 6 ? 0 : 1; }
