int g();
inline int root() { auto l=[] { static int s=g(); return s; }; return l(); }
inline int local() { struct L { int read(){return 1;} virtual ~L(){} }; return L().read(); }
inline auto lam=[] { static int s=0; return ++s; };
template<class T> int inst(T) { auto l=[] { static int s=g(); return s; }; return l(); }
inline int nested() { struct L { struct N { int h(){return 1;} }; }; return L::N().h(); }
inline int outer() { struct V { int m() { return []{static int a=g();return a;}(); } }; return V{}.m(); }
int hidden() { struct X { int meth(){return 2;} }; return X().meth()+[]{return 2;}(); }
static inline int private_root(){auto l=[] { static int s=g(); return s; }; return l();}
int uses(){return root()+local()+lam()+inst(3)+nested()+outer()+private_root();}
