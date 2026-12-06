struct Fixed { using Type = int; };
template<auto X, class F, class = typename F::Type> struct Sel {};
template<class T> struct C;
#if EARLY
int h(C<int>);
#endif
template<class T> struct C {
  friend int h(C) { return 0; }
};
C<int> c;
#if !EARLY
int h(C<int>);
#endif
template<class T> using Use = Sel<(h(C<int>{}) + sizeof(T)), Fixed>;
