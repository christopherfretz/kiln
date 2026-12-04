#ifndef CLASS_SCOPE_OUT_OF_LINE_MATRIX_H
#define CLASS_SCOPE_OUT_OF_LINE_MATRIX_H

template <class T> struct O {
  template <class U> struct I {
    virtual ~I() {}
  };
  template <> struct I<int> {
    static int sdm;
    static int sdm0;
    int f();
    int inl() { return 10; }
    inline int expl_inl();
    I();
    ~I();
    operator int() const;
    virtual int kf();
    enum class E : int;
    struct N {
      static int n;
      int g();
      N();
      ~N();
      virtual int nv();
      struct Deep {
        static int d;
        int h();
      };
    };
    struct OutN;
    friend int fr(I const &x) { return x.val; }
    int val;
  };
};

enum class O<char>::I<int>::E : int { A = 5 };

struct O<char>::I<int>::OutN {
  static int on;
  int og();
  virtual int ov();
};

inline int O<char>::I<int>::expl_inl() { return 11; }

int from_def_tu();

#endif
