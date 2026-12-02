// [expr.new]/23, [expr.new]/28 (WP-3902): template placement-new with
// non-dependent allocated type and non-dependent / value-dependent initializer
// (constructor with default argument, braced construction, array construction,
// CTAD, and throwing constructor invoking matching placement operator delete).
typedef decltype(sizeof 0) size_t;
inline void *operator new(size_t, void *p) noexcept { return p; }
inline void *operator new[](size_t, void *p) noexcept { return p; }

struct Arena {
  void *buf;
};
void *operator new(size_t, Arena);
void operator delete(void *, Arena);

struct S {
  int a;
  int b;
  S(int x, int y = 7);
  ~S();
};

template <class T> struct Box {
  T v;
  Box(T x);
  ~Box();
};

template <class P> S *place_ctor(P buf) { return new (buf) S(4); }
template <class P> S *place_list(P buf) { return new (buf) S{5, 6}; }
template <class P> S *place_array(P buf) { return new (buf) S[2]{S(1), S(2)}; }
template <class P> Box<int> *place_ctad(P buf) { return new (buf) Box(9); }
template <int N, class P> S *place_valdep(P buf) { return new (buf) S(N); }
template <int N> Box<int> *valdep_ctad() { return new (Box)(N); }

S *f1(void *buf) { return place_ctor(buf); }
S *f2(Arena a) { return place_ctor(a); }
S *f3(Arena a) { return place_list(a); }
S *f4(void *buf) { return place_array(buf); }
Box<int> *f5(Arena a) { return place_ctad(a); }
S *f6(Arena a) { return place_valdep<12>(a); }
Box<int> *f7() { return valdep_ctad<33>(); }
