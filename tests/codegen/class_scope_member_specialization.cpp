// [temp.expl.spec]/2-3 (CWG 727), [temp.spec.partial]: class-scope
// member template specializations are selected independently for each
// instantiation of the enclosing class.
template<class A> struct Outer {
  template<class T> struct Inner {
    static constexpr bool primary = true;
  };
  template<> struct Inner<int> {
    static constexpr int selected = sizeof(A);
    static int method() { return selected; }
  };
  template<class T> struct Inner<T *> {
    static constexpr bool partial = true;
  };

  template<class T> static constexpr int function(T) { return 0; }
  template<> constexpr int function<int>(int) { return sizeof(A); }

  template<class T> static constexpr int variable = 0;
  template<> constexpr int variable<int> = sizeof(A);
  template<class T> static constexpr int variable<T *> = 3;
};

static_assert(Outer<char>::Inner<int>::selected == sizeof(char));
static_assert(Outer<long>::Inner<int>::selected == sizeof(long));
static_assert(Outer<char>::Inner<char *>::partial);
static_assert(Outer<long>::Inner<long *>::partial);
static_assert(Outer<char>::Inner<char>::primary);
static_assert(Outer<long>::function(42) == sizeof(long));
static_assert(Outer<char>::function(42) == sizeof(char));
static_assert(Outer<char>::function('a') == 0);
static_assert(Outer<long>::variable<int> == sizeof(long));
static_assert(Outer<char>::variable<int> == sizeof(char));
static_assert(Outer<char>::variable<double *> == 3);
static_assert(Outer<char>::variable<double> == 0);

int use() {
  return Outer<char>::Inner<int>::method() + Outer<long>::Inner<int>::method();
}
