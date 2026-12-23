// WP-4544: both spellings have the same resolved callee. Only the
// dependent-base call uses the original dependent lookup in its symbol.
#ifdef QUALIFIED
#define ORDINARY ::f
#define DEPENDENT ::dep
#else
#define ORDINARY f
#define DEPENDENT dep
#endif

constexpr int f() { return 1; }
constexpr int dep(int n) { return n; }
int ordinary() { return ORDINARY(); }
template<class T> int ordinary_template() { return ORDINARY(); }
template int ordinary_template<int>();
template<class T> int ordinary_constraint() requires (ORDINARY() > 0) { return 1; }
template int ordinary_constraint<int>();

struct Base { static constexpr int n = 1; };
struct Empty {};
template<class T> struct D : Base, T {
  template<class U> static int constrained() requires (DEPENDENT(D::n) > 0) {
    return DEPENDENT(D::n);
  }
};
template int D<Empty>::constrained<int>();

template<class T> struct P;
template<class T> struct P<T*> : Base, T {
  template<class U> static int partial() requires (DEPENDENT(P<T*>::n) > 0) {
    return DEPENDENT(P<T*>::n);
  }
};
template int P<Empty*>::partial<int>();
