// Interface unit for class-scope-member-fn-spec-link-run.cpp (WP-4056):
// instantiated class-scope explicit specialization of a member function
// template (`O<char>::mt<int>()`) and polymorphic class-scope explicit
// specialization (`V<char>::I<int>`) in a named module. Both are instantiated
// from the enclosing class template and must emit vague (`linkonce_odr`)
// linkage so multiple importing translation units link cleanly.
export module csmfsl;

export template <class T> struct O {
  template <class U> int mt() { return 1; }
  template <> int mt<int>() { return 2; }
  template <> inline int mt<double>() { return 3; }
};

export O<short> csmfsl_preinst;

export template <class T> struct V {
  template <class U> struct I {};
  template <> struct I<int> {
    virtual int vf() { return 10; }
    int mf() { return 11; }
  };
};
