// [temp.over.link]/6, [temp.friend]/1, [temp.constr.decl]: non-template nested
// `struct S` inside a class template `O<T>` befriending a member class template
// `In` of `O<T>` via:
// 1. unqualified `template<int v> requires (v > 0) friend struct In;`
// 2. qualified   `template<int v> requires (v > 0) friend struct O::In;`
// 3. unqualified `template<C U> friend struct In;`
// 4. qualified   `template<C U> friend struct O::In;`
// All four match `In`'s head and grant private access (WP-3782).
//@ expect: compile-ok

template <class T> struct O1 {
  template <int v> requires (v > 0) struct In;
  struct S {
    template <int v> requires (v > 0) friend struct In;
  private:
    int secret = 11;
  };
  template <int v> requires (v > 0) struct In {
    static int read(const S& s) { return s.secret; }
  };
};

template <class T> struct O2 {
  template <int v> requires (v > 0) struct In;
  struct S {
    template <int v> requires (v > 0) friend struct O2::In;
  private:
    int secret = 22;
  };
  template <int v> requires (v > 0) struct In {
    static int read(const S& s) { return s.secret; }
  };
};

template <class U> concept C = sizeof(U) > 0;

template <class T> struct O3 {
  template <C U> struct In;
  struct S {
    template <C U> friend struct In;
  private:
    int secret = 33;
  };
  template <C U> struct In {
    static int read(const S& s) { return s.secret; }
  };
};

template <class T> struct O4 {
  template <C U> struct In;
  struct S {
    template <C U> friend struct O4::In;
  private:
    int secret = 44;
  };
  template <C U> struct In {
    static int read(const S& s) { return s.secret; }
  };
};

O1<int>::S s1;
O2<int>::S s2;
O3<int>::S s3;
O4<int>::S s4;

int check() {
  return O1<int>::In<1>::read(s1)
       + O2<int>::In<1>::read(s2)
       + O3<int>::In<int>::read(s3)
       + O4<int>::In<int>::read(s4);
}
