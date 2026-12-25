// WP-5674: as var_template_named_only.cpp for static data member templates
// ([temp.static], [temp.mem]) and, as controls that were already right, for
// static data members of class templates ([temp.inst]/3).
struct P { P(int); ~P(); int id; };
struct M {
  template<int I> static inline P in = P(I);
  template<int I> static P out;
  template<class T> static inline P part = P(1);
  template<class T> static inline P part<T *> = P(2);
  template<int I> [[gnu::used]] static inline int kept = I;
  struct N { template<int I> static inline P nested = P(I); };
};
template<int I> P M::out = P(I);
template<class T> struct C {
  static P m;
  static inline P im = P(3);
  template<int I> static inline P in = P(I);
  template<int I> static P out;
};
template<class T> P C<T>::m = P(4);
template<class T> template<int I> P C<T>::out = P(I);
template<> struct C<char> { template<int I> static inline P in = P(I); };
template struct C<long>;
extern template struct C<short>;

#define ALL(I, X) F(M::in<I>) F(M::out<I>) F(M::part<char[I]>) F(M::part<char (*)[I]>) F(M::kept<I>) F(M::N::nested<I>) \
  F(C<X>::m) F(C<X>::im) F(C<X>::in<I>) F(C<X>::out<I>) F(C<char>::in<I>) F(C<long>::in<I>) F(C<short>::in<I>)
#define F(v) + sizeof(v)
unsigned long size = 0 ALL(1, int);
#undef F
#define F(v) v;
template<class T> concept Names = requires { ALL(2, float) };
int constraint = Names<int>;
#undef F
// Control: used after the mention.
void take(const void *);
#define F(v) take(&v);
void used() { ALL(1, int) }
